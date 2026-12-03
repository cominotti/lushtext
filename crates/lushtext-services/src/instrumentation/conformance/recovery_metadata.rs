// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery-metadata conformance driver (`M-8`).
//!
//! Runs real `recovery_metadata::load_enveloped_json_or_default` against
//! `backend_tap` I/O faults (`EACCES`, `EIO`, `EMFILE`-class errors) and
//! compares every outcome, replacement eligibility, and on-disk file state in
//! lockstep with the Kani-verified [`crate::persistence::recovery_metadata::policy`].
//!
//! Compiled only under `cfg(test)` and `test-utils`.

use std::io;
use std::path::Path;

use serde_json::Value;

use crate::filesystem::backend_tap::{self as tap, Address, Injected, TapPlan};
use crate::filesystem::{PathStatus, fixture, metadata as fs_metadata};
use crate::persistence::json_format::{KIND_SESSION, KIND_WORKSPACE_STATE};
use crate::persistence::recovery_metadata::{
    RecoveryLoad, RecoveryLoadConfig, RecoveryLoadOutcome, RecoveryMetadataClass,
    RecoveryPreservation, RecoveryProblem, ShouldQuarantine, decide_recovery_action,
    load_enveloped_json_or_default,
};

/// Initial on-disk state seeded for one recovery conformance case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoverySeedState {
    /// Valid v1 envelope.
    ValidV1,
    /// Invalid JSON syntax.
    MalformedJson,
    /// Valid JSON with wrong envelope kind.
    WrongKind,
    /// Valid envelope with older unsupported version (`0`).
    OlderVersion0,
    /// Valid envelope with newer future version (`2`).
    FutureVersion2,
    /// Valid envelope exceeding `max_bytes`.
    Oversized,
    /// Target path is a directory instead of a regular file.
    DirectoryTarget,
}

impl RecoverySeedState {
    /// Every seeded state covered by deterministic and property runs.
    pub const ALL: [Self; 7] = [
        Self::ValidV1,
        Self::MalformedJson,
        Self::WrongKind,
        Self::OlderVersion0,
        Self::FutureVersion2,
        Self::Oversized,
        Self::DirectoryTarget,
    ];
}

/// Fault injected during recovery loading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryFaultKind {
    /// No backend fault.
    None,
    /// `path_status` fails with `EMFILE`-like `Other` error.
    MetadataEmfile,
    /// `file_facts` fails with `PermissionDenied` (`EACCES`).
    StatPermissionDenied,
    /// `fs_read::bytes` fails with `Other` (`EIO`).
    ReadEio,
    /// Quarantine directory is blocked by a regular file.
    BlockedQuarantine,
}

impl RecoveryFaultKind {
    /// Every fault kind covered by deterministic and property runs.
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::MetadataEmfile,
        Self::StatPermissionDenied,
        Self::ReadEio,
        Self::BlockedQuarantine,
    ];
}

/// Typed conformance failure when real recovery behavior diverges from the proven policy.
#[derive(Debug, thiserror::Error)]
pub enum RecoveryConformanceError {
    /// Target directory could not be checked on disk.
    #[error("failed to inspect recovery path {}: {source}", path.display())]
    Inspect {
        /// Inspected path.
        path: std::path::PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// Real outcome or replacement permission diverged from `decide_recovery_action`.
    #[error("recovery conformance divergence ({seed:?}, {fault:?}): {detail}")]
    PolicyDivergence {
        /// Seeded target state.
        seed: RecoverySeedState,
        /// Injected fault kind.
        fault: RecoveryFaultKind,
        /// Specific mismatch detail.
        detail: String,
    },
}

/// Run one lockstep recovery conformance check inside `root`.
///
/// # Errors
///
/// Returns [`RecoveryConformanceError`] if the real loader diverges from
/// [`decide_recovery_action`] or fails to preserve live files when required.
pub fn check_recovery_case(
    root: &Path,
    seed: RecoverySeedState,
    fault: RecoveryFaultKind,
    extra_tag: &str,
) -> Result<(), RecoveryConformanceError> {
    let data_dir = root.join("data");
    fixture::create_dir_all(&data_dir);
    let target = data_dir.join("workspaces.json");
    let blocked_quarantine = data_dir.join("blocked-quarantine");

    let sanitized_tag: String = extra_tag
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(24)
        .collect();

    let mut seeded_bytes: Option<String> = None;
    match seed {
        RecoverySeedState::ValidV1 => {
            let text = format!(
                r#"{{"kind":"{KIND_WORKSPACE_STATE}","version":1,"data":{{"tag":"{sanitized_tag}"}}}}"#
            );
            fixture::write_text(&target, &text);
            seeded_bytes = Some(text);
        }
        RecoverySeedState::MalformedJson => {
            let text = format!("{{not-json-{sanitized_tag}");
            fixture::write_text(&target, &text);
            seeded_bytes = Some(text);
        }
        RecoverySeedState::WrongKind => {
            let text = format!(
                r#"{{"kind":"{KIND_SESSION}","version":1,"data":{{"tag":"{sanitized_tag}"}}}}"#
            );
            fixture::write_text(&target, &text);
            seeded_bytes = Some(text);
        }
        RecoverySeedState::OlderVersion0 => {
            let text = format!(
                r#"{{"kind":"{KIND_WORKSPACE_STATE}","version":0,"data":{{"tag":"{sanitized_tag}"}}}}"#
            );
            fixture::write_text(&target, &text);
            seeded_bytes = Some(text);
        }
        RecoverySeedState::FutureVersion2 => {
            let text = format!(
                r#"{{"kind":"{KIND_WORKSPACE_STATE}","version":2,"data":{{"tag":"{sanitized_tag}"}}}}"#
            );
            fixture::write_text(&target, &text);
            seeded_bytes = Some(text);
        }
        RecoverySeedState::Oversized => {
            let text = format!(
                r#"{{"kind":"{KIND_WORKSPACE_STATE}","version":1,"data":{{"pad":"{sanitized_tag}0123456789abcdef"}}}}"#
            );
            fixture::write_text(&target, &text);
            seeded_bytes = Some(text);
        }
        RecoverySeedState::DirectoryTarget => {
            fixture::create_dir_all(&target);
        }
    }

    let mut config =
        RecoveryLoadConfig::new(&data_dir, &target, RecoveryMetadataClass::WorkspaceState);
    if seed == RecoverySeedState::Oversized {
        config = config.with_max_bytes(lushtext_model::values::Bytes::from_bytes(8));
    }
    if fault == RecoveryFaultKind::BlockedQuarantine {
        fixture::write_text(&blocked_quarantine, "quarantine blocker");
        config = config.with_quarantine_dir(&blocked_quarantine);
    }

    let tap_plan = match fault {
        RecoveryFaultKind::None | RecoveryFaultKind::BlockedQuarantine => TapPlan::record(),
        RecoveryFaultKind::MetadataEmfile => TapPlan::record().inject(
            Address::ScopeWide { call: 0 },
            Injected::Kind(io::ErrorKind::Other, "EMFILE"),
        ),
        RecoveryFaultKind::StatPermissionDenied => TapPlan::record().inject(
            Address::ScopeWide { call: 1 },
            Injected::Kind(io::ErrorKind::PermissionDenied, "EACCES"),
        ),
        RecoveryFaultKind::ReadEio => TapPlan::record().inject(
            Address::ScopeWide { call: 2 },
            Injected::Kind(io::ErrorKind::Other, "EIO"),
        ),
    };

    let tap_guard = tap::install(tap_plan);
    let result: RecoveryLoad<Value> = load_enveloped_json_or_default(&config, KIND_WORKSPACE_STATE);
    let _trace = tap_guard.finish();

    let is_regular = seed != RecoverySeedState::DirectoryTarget;
    let should_hit_io_fault = match fault {
        RecoveryFaultKind::None | RecoveryFaultKind::BlockedQuarantine => false,
        RecoveryFaultKind::MetadataEmfile => true,
        RecoveryFaultKind::StatPermissionDenied => is_regular,
        RecoveryFaultKind::ReadEio => is_regular && seed != RecoverySeedState::Oversized,
    };

    if seed == RecoverySeedState::ValidV1 && !should_hit_io_fault {
        if result.outcome != RecoveryLoadOutcome::Loaded || !result.diagnostics.is_empty() {
            return Err(RecoveryConformanceError::PolicyDivergence {
                seed,
                fault,
                detail: format!("expected Loaded with empty diagnostics, got {result:?}"),
            });
        }
        return Ok(());
    }

    let Some(diag) = result.diagnostics.first() else {
        return Err(RecoveryConformanceError::PolicyDivergence {
            seed,
            fault,
            detail: format!("expected recovery diagnostic, got {:?}", result.outcome),
        });
    };

    if should_hit_io_fault && !matches!(diag.problem, RecoveryProblem::Unreadable { .. }) {
        return Err(RecoveryConformanceError::PolicyDivergence {
            seed,
            fault,
            detail: format!(
                "expected Unreadable problem under fault, got {:?}",
                diag.problem
            ),
        });
    }

    let expected =
        decide_recovery_action(diag.problem.policy_kind(), diag.preservation.as_attempt());
    if result.outcome != expected.load_outcome
        || result.replacement_allowed() != expected.replacement.is_allowed()
        || diag.disposition() != expected
    {
        return Err(RecoveryConformanceError::PolicyDivergence {
            seed,
            fault,
            detail: format!(
                "outcome={:?} replacement={} vs expected={expected:?}",
                result.outcome,
                result.replacement_allowed()
            ),
        });
    }

    if expected.quarantine == ShouldQuarantine::No {
        if diag.preservation != RecoveryPreservation::PreservedInPlace {
            return Err(RecoveryConformanceError::PolicyDivergence {
                seed,
                fault,
                detail: format!("expected PreservedInPlace, got {:?}", diag.preservation),
            });
        }
        let status = fs_metadata::path_status(&target).map_err(|source| {
            RecoveryConformanceError::Inspect {
                path: target.clone(),
                source,
            }
        })?;
        if seed == RecoverySeedState::DirectoryTarget {
            if status != PathStatus::Directory {
                return Err(RecoveryConformanceError::PolicyDivergence {
                    seed,
                    fault,
                    detail: format!("directory target mutated to {status:?}"),
                });
            }
        } else if let Some(expected_text) = seeded_bytes
            && (status != PathStatus::File || fixture::read_text(&target) != expected_text)
        {
            return Err(RecoveryConformanceError::PolicyDivergence {
                seed,
                fault,
                detail: "live file content changed when quarantine was forbidden".to_string(),
            });
        }
    } else if expected.replacement.is_allowed() {
        let Some(quarantine_path) = diag.preservation.quarantine_path() else {
            return Err(RecoveryConformanceError::PolicyDivergence {
                seed,
                fault,
                detail: "replacement allowed without quarantine path".to_string(),
            });
        };
        if let Some(expected_text) = seeded_bytes
            && fixture::read_text(quarantine_path) != expected_text
        {
            return Err(RecoveryConformanceError::PolicyDivergence {
                seed,
                fault,
                detail: "quarantined bytes did not match original file".to_string(),
            });
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn exhaustive_recovery_matrix_conforms_to_proven_policy() {
        for seed in RecoverySeedState::ALL {
            for fault in RecoveryFaultKind::ALL {
                let dir = TempDir::new().expect("temp dir");
                check_recovery_case(dir.path(), seed, fault, "matrix")
                    .unwrap_or_else(|error| panic!("failed for ({seed:?}, {fault:?}): {error}"));
            }
        }
    }
}
