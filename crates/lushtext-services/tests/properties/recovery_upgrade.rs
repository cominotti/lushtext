// SPDX-License-Identifier: GPL-3.0-or-later

//! Property-driven lockstep conformance tests for `recovery_metadata` and `format_upgrade`.

use lushtext_services::instrumentation::conformance::format_upgrade::{
    FormatUpgradeConformanceScenario, check_format_upgrade_case,
};
use lushtext_services::instrumentation::conformance::recovery_metadata::{
    RecoveryFaultKind, RecoverySeedState, check_recovery_case,
};
use proptest::prelude::*;
use tempfile::TempDir;

use crate::support;

proptest! {
    #![proptest_config(support::property_config())]

    #[test]
    fn recovery_metadata_conforms_to_policy_across_generated_faults(
        seed in prop::sample::select(RecoverySeedState::ALL.to_vec()),
        fault in prop::sample::select(RecoveryFaultKind::ALL.to_vec()),
        tag in "[a-zA-Z0-9]{0,16}",
    ) {
        let dir = TempDir::new().map_err(|error| TestCaseError::fail(error.to_string()))?;
        check_recovery_case(dir.path(), seed, fault, &tag)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
    }

    #[test]
    fn format_upgrade_conforms_to_staged_policy_and_guards(
        fail_first_write in any::<bool>(),
        group_len in 2usize..=4usize,
        fail_index in 0usize..4usize,
        tag in "[a-zA-Z0-9]{1,8}",
    ) {
        let dir1 = TempDir::new().map_err(|error| TestCaseError::fail(error.to_string()))?;
        check_format_upgrade_case(
            dir1.path(),
            FormatUpgradeConformanceScenario::MidConvertWriteFault { fail_first_write },
            &tag,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;

        let dir2 = TempDir::new().map_err(|error| TestCaseError::fail(error.to_string()))?;
        check_format_upgrade_case(
            dir2.path(),
            FormatUpgradeConformanceScenario::GuardedGroupConversionFailure {
                group_len,
                fail_index,
            },
            &tag,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;

        let dir3 = TempDir::new().map_err(|error| TestCaseError::fail(error.to_string()))?;
        check_format_upgrade_case(
            dir3.path(),
            FormatUpgradeConformanceScenario::StartFreshConcurrentTargetGuardAndIdentity,
            &tag,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
    }
}
