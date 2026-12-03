// SPDX-License-Identifier: GPL-3.0-or-later

//! Property-based lockstep conformance for the 2-phase write-ahead
//! `migration_ledger` protocol (`harden-rename-migration-and-sidecar-atomicity`).

use lushtext_model::persistence::migration_ledger::protocol::PathSlot;
use lushtext_services::instrumentation::conformance::migration_ledger::{
    MigrationConformanceOp, check_migration_ledger_script,
};
use proptest::prelude::*;
use tempfile::TempDir;

use crate::support;

fn path_slot_strategy() -> impl Strategy<Value = PathSlot> {
    prop_oneof![Just(PathSlot::A), Just(PathSlot::B), Just(PathSlot::C),]
}

fn conformance_op_strategy() -> impl Strategy<Value = MigrationConformanceOp> {
    prop_oneof![
        2 => (path_slot_strategy(), path_slot_strategy())
            .prop_map(|(from, to)| MigrationConformanceOp::BeginPreRename { from, to }),
        2 => Just(MigrationConformanceOp::ExecuteDiskRename),
        2 => Just(MigrationConformanceOp::CommitRename),
        3 => Just(MigrationConformanceOp::StepNextKind { fail_kind: false }),
        1 => Just(MigrationConformanceOp::StepNextKind { fail_kind: true }),
        1 => Just(MigrationConformanceOp::SimulateCrash),
        2 => Just(MigrationConformanceOp::Reconcile { fail_kind: false }),
        1 => Just(MigrationConformanceOp::RetryEntry {
            entry_idx: 0,
            fail_kind: false,
        }),
        1 => Just(MigrationConformanceOp::DismissEntry { entry_idx: 0 }),
        1 => (0u8..3).prop_map(|mode| MigrationConformanceOp::InjectAmbiguousDiskState { mode }),
    ]
}

proptest! {
    #![proptest_config(support::property_config())]

    #[test]
    fn migration_ledger_shell_conforms_to_proven_protocol_model(
        ops in prop::collection::vec(conformance_op_strategy(), 1..20)
    ) {
        let temp = TempDir::new().expect("tempdir for migration conformance");
        check_migration_ledger_script(temp.path(), &ops);
    }
}
