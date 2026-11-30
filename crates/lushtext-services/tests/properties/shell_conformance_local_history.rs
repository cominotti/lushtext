// SPDX-License-Identifier: GPL-3.0-or-later

//! Local-history state-machine conformance over generated scripts
//! (`extend-shell-conformance-replace-and-history` D3).
//!
//! Drives `capture_snapshot_for_path_with_caps`,
//! `preserve_snapshot_for_path_with_caps`, `list_snapshots_for_path_recovering`,
//! `load_snapshot_for_path`, `move_path_tree_with_caps`, and
//! `reconcile_lineages_with_budget` against an abstract reference state
//! machine under `backend_tap` faults, `CrossDevice` fallback, cleanup
//! failures, and corrupt/missing `index.json` injections.

use lushtext_services::instrumentation::conformance::local_history::{
    CorruptionKind, DEFAULT_TEST_CAPS, HISTORY_DOCS, HistoryFault, LocalHistoryIndexedOp,
    LocalHistoryReachCounts, MoveRoute, check_local_history_indexed_script,
};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{
    Config as ProptestConfig, RngAlgorithm, TestCaseError, TestRng, TestRunner,
};

use crate::support;

const DEFAULT_MAX_OPS: usize = 16;
const DEEP_MAX_OPS: usize = 32;

fn history_conformance_config() -> ProptestConfig {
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

fn history_fault_strategy() -> impl Strategy<Value = HistoryFault> {
    prop_oneof![
        9 => Just(HistoryFault::None),
        1 => (0usize..18).prop_map(HistoryFault::ScopeWide),
        1 => Just(HistoryFault::WriteSyncDir),
        1 => Just(HistoryFault::WriteRename),
    ]
}

fn move_route_strategy() -> impl Strategy<Value = MoveRoute> {
    prop_oneof![
        Just(MoveRoute::FileAToB),
        Just(MoveRoute::FileBToA),
        Just(MoveRoute::DirSubToMoved),
        Just(MoveRoute::DirMovedToSub),
    ]
}

fn corruption_kind_strategy() -> impl Strategy<Value = CorruptionKind> {
    prop_oneof![
        3 => Just(CorruptionKind::MalformedJson),
        1 => Just(CorruptionKind::MissingIndex),
        1 => Just(CorruptionKind::IndexIsDirectory),
        1 => Just(CorruptionKind::AmbiguousExtraFile),
        1 => Just(CorruptionKind::DeleteOneBody),
        2 => Just(CorruptionKind::MismatchedDirectory),
    ]
}

fn history_indexed_op_strategy() -> impl Strategy<Value = LocalHistoryIndexedOp> {
    (
        (
            any::<usize>(),
            0usize..HISTORY_DOCS,
            0usize..6,
            any::<bool>(),
            0u8..4,
            prop_oneof![Just(0u64), Just(5_000u64), Just(86_400_000u64)],
            any::<usize>(),
        ),
        (
            move_route_strategy(),
            prop::bool::weighted(0.35),
            prop::bool::weighted(0.25),
            corruption_kind_strategy(),
            1usize..6,
            history_fault_strategy(),
        ),
    )
        .prop_map(
            |(
                (op_index, doc_idx, payload_idx, dedup, origin_idx, backdate_ms, snapshot_idx),
                (route, cross_device, fail_cleanup, corruption, max_lineages, fault),
            )| LocalHistoryIndexedOp {
                op_index,
                doc_idx,
                payload_idx,
                dedup,
                origin_idx,
                backdate_ms,
                snapshot_idx,
                route,
                cross_device,
                fail_cleanup,
                corruption,
                max_lineages,
                fault,
            },
        )
}

fn history_script_strategy(max_ops: usize) -> impl Strategy<Value = Vec<LocalHistoryIndexedOp>> {
    let min_long = 10.min(max_ops);
    prop_oneof![
        1 => prop::collection::vec(history_indexed_op_strategy(), 1..=max_ops),
        3 => prop::collection::vec(history_indexed_op_strategy(), min_long..=max_ops),
    ]
}

proptest! {
    #![proptest_config(history_conformance_config())]

    /// Every generated local-history script with small retention caps (`3` / `5`),
    /// renames (`CrossDevice` fallback + cleanup failure), corrupt/missing index
    /// injections, reconciliation, and `backend_tap` faults preserves snapshot
    /// integrity and retention bounds.
    #[test]
    fn generated_local_history_scripts_conform_to_reference_model(
        ops in history_script_strategy(configured_max_ops())
    ) {
        let root = tempfile::tempdir().expect("tempdir");
        check_local_history_indexed_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
    }
}

/// Deterministic reach check over the fixed ChaCha seed: verifies that the
/// local-history generator reaches capture, dedup, CR/CRLF normalization,
/// per-document and global retention pruning, `move_path_tree`, `CrossDevice`,
/// corrupt repair, and reconcile within the default 64-case budget.
#[test]
fn local_history_conformance_strategy_reaches_every_stage() {
    let strategy = history_script_strategy(DEFAULT_MAX_OPS);
    let config = ProptestConfig {
        cases: support::DEFAULT_PROPERTY_CASES,
        ..history_conformance_config()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let mut totals = LocalHistoryReachCounts::default();

    for _ in 0..support::DEFAULT_PROPERTY_CASES {
        let tree = strategy
            .new_tree(&mut runner)
            .expect("generate local-history script for reach check");
        let ops = tree.current();
        let root = tempfile::tempdir().expect("tempdir");
        let counts = check_local_history_indexed_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("reach script should conform to local-history model");
        totals.add_assign(&counts);
    }

    assert!(
        totals.captures_stored >= 100,
        "captures_stored={}",
        totals.captures_stored
    );
    assert!(
        totals.captures_deduped >= 5,
        "captures_deduped={}",
        totals.captures_deduped
    );
    assert!(
        totals.normalized_captures >= 20,
        "normalized_captures={}",
        totals.normalized_captures
    );
    assert!(
        totals.per_doc_prunes >= 5,
        "per_doc_prunes={}",
        totals.per_doc_prunes
    );
    assert!(
        totals.global_prunes >= 5,
        "global_prunes={}",
        totals.global_prunes
    );
    assert!(totals.move_trees >= 30, "move_trees={}", totals.move_trees);
    assert!(
        totals.move_cross_device >= 5,
        "move_cross_device={}",
        totals.move_cross_device
    );
    assert!(
        totals.corrupt_repairs >= 3,
        "corrupt_repairs={}",
        totals.corrupt_repairs
    );
    assert!(totals.reconciles >= 20, "reconciles={}", totals.reconciles);
    assert!(
        totals.faults_injected >= 15,
        "faults_injected={}",
        totals.faults_injected
    );
}
