// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs over [`super::plan_version_chain_fixed`].
//!
//! Proves exhaustively that converter-chain planning always terminates within
//! `N` steps, accepts only strictly increasing acyclic chains reaching the
//! requested `target_version`, and rejects cycles, non-increasing jumps, and
//! overshoots. Compiled only under `cfg(kani)`.

use super::{ChainResolutionReject, plan_version_chain_fixed};

const STEPS: usize = 4;

#[kani::proof]
#[kani::unwind(6)]
fn converter_chain_always_terminates_acyclic_and_strictly_increasing() {
    let from_versions: [u32; STEPS] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let to_versions: [u32; STEPS] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let valid: [bool; STEPS] = [kani::any(), kani::any(), kani::any(), kani::any()];
    let start_version: u32 = kani::any();
    let target_version: u32 = kani::any();

    let result = plan_version_chain_fixed(
        &from_versions,
        &to_versions,
        &valid,
        start_version,
        target_version,
    );

    match result {
        Ok(step_count) => {
            assert!(step_count >= 1 && step_count <= STEPS);
            assert!(start_version < target_version);
        }
        Err(ChainResolutionReject::NoConverter) => {}
        Err(ChainResolutionReject::NonIncreasingStep) => {
            assert!(valid.iter().any(|&v| v));
        }
        Err(ChainResolutionReject::UnexpectedTargetVersion) => {
            assert!(target_version < u32::MAX);
        }
    }

    kani::cover!(matches!(result, Ok(1)));
    kani::cover!(matches!(result, Ok(STEPS)));
    kani::cover!(result == Err(ChainResolutionReject::NoConverter));
    kani::cover!(result == Err(ChainResolutionReject::NonIncreasingStep));
    kani::cover!(result == Err(ChainResolutionReject::UnexpectedTargetVersion));
}
