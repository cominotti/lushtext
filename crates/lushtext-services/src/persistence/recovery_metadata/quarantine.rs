// SPDX-License-Identifier: GPL-3.0-or-later

//! Human-inspectable quarantine filename formatting for recovery metadata.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    MAX_QUARANTINE_NAME_ATTEMPTS, PreservationAttempt, RecoveryDiagnostic, RecoveryLoadConfig,
    RecoveryPreservation, RecoveryProblem, decide_recovery_action,
};
use crate::filesystem::{
    PathStatus, WriteLabel, metadata as fs_metadata, read as fs_read, write as fs_write,
};

/// Move damaged metadata out of the normal load path before callers write replacements.
///
/// If durable rename fails but bounded bytes were already read, copying those
/// bytes to quarantine still preserves evidence; callers must honor
/// `replacement_allowed()` before writing any repaired/default value.
pub(super) fn preserve_original(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    bytes: Option<&[u8]>,
) -> RecoveryPreservation {
    if !decide_recovery_action(problem.policy_kind(), PreservationAttempt::NotNeeded)
        .quarantine
        .is_yes()
    {
        return RecoveryPreservation::PreservedInPlace;
    }

    let quarantine_dir = config.quarantine_dir();
    if let Err(error) = fs_write::create_dir_all_durable(&quarantine_dir) {
        return RecoveryPreservation::Failed {
            detail: format!(
                "failed to create quarantine directory {}: {error}",
                quarantine_dir.display()
            ),
        };
    }

    let quarantine_path = match next_quarantine_path(&quarantine_dir, config, problem) {
        Ok(path) => path,
        Err(error) => {
            return RecoveryPreservation::Failed {
                detail: format!("failed to allocate quarantine path: {error}"),
            };
        }
    };

    match fs_write::rename_durable(config.path, &quarantine_path) {
        Ok(()) => RecoveryPreservation::Quarantined {
            path: quarantine_path,
        },
        Err(rename_error) => match bytes {
            Some(bytes) => {
                match fs_write::atomic_replace(
                    &quarantine_path,
                    WriteLabel::RECOVERY_QUARANTINE,
                    bytes,
                ) {
                    Ok(()) => RecoveryPreservation::CopiedToQuarantine {
                        path: quarantine_path,
                    },
                    Err(copy_error) => RecoveryPreservation::Failed {
                        detail: format!(
                            "rename failed: {rename_error}; copy failed: {}",
                            copy_error.into_io_error()
                        ),
                    },
                }
            }
            None => RecoveryPreservation::Failed {
                detail: format!(
                    "rename failed and no bounded bytes were available: {rename_error}"
                ),
            },
        },
    }
}

/// Copy `config.path` into the quarantine as evidence of `problem`, leaving
/// the original where it is (at most `config.max_bytes`).
///
/// A caller that must keep the original in place, because a cleanup marker
/// or a later pass still reads it, records this preservation instead of
/// moving the file. Returns the diagnostic with its preservation outcome.
#[must_use]
pub fn copy_into_quarantine(
    config: &RecoveryLoadConfig<'_>,
    problem: RecoveryProblem,
) -> RecoveryDiagnostic {
    let preservation = copy_original_into_quarantine(config, &problem);
    RecoveryDiagnostic::with_preservation(config.class, config.path, problem, preservation)
}

fn copy_original_into_quarantine(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
) -> RecoveryPreservation {
    let capacity_hint = fs_metadata::file_stat(config.path)
        .map_or(0, |facts| facts.byte_size)
        .min(config.max_bytes.as_bytes());
    let bytes = match fs_read::bounded_bytes(
        config.path,
        config.max_bytes.as_bytes(),
        capacity_hint,
        || false,
    ) {
        Ok(bytes) => bytes,
        Err(error) => {
            return RecoveryPreservation::Failed {
                detail: format!("failed to read the original for quarantine: {error}"),
            };
        }
    };
    let quarantine_dir = config.quarantine_dir();
    if let Err(error) = fs_write::create_dir_all_durable(&quarantine_dir) {
        return RecoveryPreservation::Failed {
            detail: format!(
                "failed to create quarantine directory {}: {error}",
                quarantine_dir.display()
            ),
        };
    }
    let quarantine_path = match next_quarantine_path(&quarantine_dir, config, problem) {
        Ok(path) => path,
        Err(error) => {
            return RecoveryPreservation::Failed {
                detail: format!("failed to allocate quarantine path: {error}"),
            };
        }
    };
    match fs_write::atomic_replace(&quarantine_path, WriteLabel::RECOVERY_QUARANTINE, &bytes) {
        Ok(()) => RecoveryPreservation::CopiedKeepingOriginal {
            path: quarantine_path,
        },
        Err(error) => RecoveryPreservation::Failed {
            detail: format!("copy failed: {}", error.into_io_error()),
        },
    }
}

/// Allocate a unique quarantine filename without overwriting earlier evidence.
fn next_quarantine_path(
    quarantine_dir: &Path,
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
) -> io::Result<PathBuf> {
    for attempt in 0..MAX_QUARANTINE_NAME_ATTEMPTS {
        let name = quarantine_file_name(config, problem, attempt);
        let candidate = quarantine_dir.join(name);
        match fs_metadata::path_status(&candidate) {
            Ok(PathStatus::Missing) => return Ok(candidate),
            Ok(PathStatus::File | PathStatus::Directory | PathStatus::Other) => {}
            Err(error) => return Err(error),
        }
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not find a free quarantine filename",
    ))
}

/// Build the human-inspectable quarantine filename for one recovery problem.
pub(super) fn quarantine_file_name(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    attempt: u32,
) -> String {
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let hash = quarantine_hash(config, problem);
    let extension = sanitized_extension(config.path);
    let suffix = if attempt == 0 {
        String::new()
    } else {
        format!("-{attempt}")
    };
    format!(
        "{now_nanos}-{}-{}-{hash:016x}{suffix}.{extension}",
        config.class.slug(),
        problem.category()
    )
}

pub(super) fn quarantine_hash(config: &RecoveryLoadConfig<'_>, problem: &RecoveryProblem) -> u64 {
    let mut hasher = DefaultHasher::new();
    config.path.hash(&mut hasher);
    config.class.slug().hash(&mut hasher);
    problem.category().hash(&mut hasher);
    hasher.finish()
}

pub(super) fn sanitized_extension(path: &Path) -> String {
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .map(sanitize_component)
        .filter(|extension| !extension.is_empty());

    extension.unwrap_or_else(|| "metadata".to_string())
}

pub(super) fn sanitize_component(component: &str) -> String {
    component
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}
