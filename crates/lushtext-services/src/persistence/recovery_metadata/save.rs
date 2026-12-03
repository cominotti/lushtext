// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe replacement preparation and durable saving for recovery-aware JSON files.

use std::io;
use std::path::Path;

use lushtext_model::values::Bytes;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{
    RecoveryDiagnostic, RecoveryLoad, RecoveryLoadConfig, RecoveryLoadOutcome,
    RecoveryMetadataError, RecoveryProblem, RecoveryRepair, default_after_problem,
    recovery_problem_from_json_format,
};
use crate::filesystem::{
    PathStatus, WriteLabel, metadata as fs_metadata, read as fs_read, write as fs_write,
};
use crate::persistence::json_format::{self, JsonEnvelopeRef};

/// Ensure `path`'s parent directory exists durably and acquire its in-process
/// [`fs_write::TargetWriteGuard`].
///
/// # Errors
///
/// Returns `MissingParent`, `CreateDir`, or `Write` if parent creation or target
/// canonicalization/locking fails rather than proceeding unguarded.
pub(crate) fn acquire_guarded_parent_and_target(
    path: &Path,
) -> Result<fs_write::TargetWriteGuard, RecoveryMetadataError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| RecoveryMetadataError::MissingParent {
            path: path.to_path_buf(),
        })?;
    fs_write::create_dir_all_durable(parent).map_err(|source| {
        RecoveryMetadataError::CreateDir {
            path: parent.to_path_buf(),
            source,
        }
    })?;
    fs_write::TargetWriteGuard::acquire(path).map_err(|source| RecoveryMetadataError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Acquire `TargetWriteGuard` when `path`'s parent directory already exists,
/// returning `Ok(None)` when the directory does not exist yet.
///
/// # Errors
///
/// Returns `MissingParent` or `Write` if the path has no parent or target
/// identity resolution fails inside an existing parent directory.
pub(crate) fn acquire_existing_parent_target_guard(
    path: &Path,
) -> Result<Option<fs_write::TargetWriteGuard>, RecoveryMetadataError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| RecoveryMetadataError::MissingParent {
            path: path.to_path_buf(),
        })?;
    if !fs_metadata::exists(parent) {
        return Ok(None);
    }
    fs_write::TargetWriteGuard::acquire(path)
        .map(Some)
        .map_err(|source| RecoveryMetadataError::Write {
            path: path.to_path_buf(),
            source,
        })
}

/// Write recovery metadata through the same durable JSON path as other state.
///
/// Callers should only use this after checking `replacement_allowed()` on the
/// load result that made the write necessary.
///
/// # Errors
///
/// Returns an error when the parent directory is absent or unwritable, the value
/// cannot serialize, or the durable replacement fails.
pub fn save_json_path<T: Serialize>(path: &Path, value: &T) -> Result<(), RecoveryMetadataError> {
    let parent = path
        .parent()
        .ok_or_else(|| RecoveryMetadataError::MissingParent {
            path: path.to_path_buf(),
        })?;
    fs_write::create_dir_all_durable(parent).map_err(|source| {
        RecoveryMetadataError::CreateDir {
            path: parent.to_path_buf(),
            source,
        }
    })?;
    fs_write::atomic_replace_stream(path, WriteLabel::JSON, |writer| {
        serde_json::to_writer_pretty(writer, value).map_err(io::Error::other)
    })
    .map_err(|error| RecoveryMetadataError::Write {
        path: path.to_path_buf(),
        source: error.into_io_error(),
    })
}

/// Write a v1 envelope after preserving unsupported current metadata if needed.
///
/// This helper is intentionally stricter than a plain atomic replace: callers
/// get an error when an existing unsupported file cannot be quarantined or
/// copied first, so default v1 state never overwrites the only evidence of old
/// or damaged metadata.
///
/// # Errors
///
/// Returns an error when the current file is unsafe to replace, the parent
/// directory cannot be created, serialization fails, or the durable write fails.
pub fn save_enveloped_json_path<T: Serialize + DeserializeOwned>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    value: &T,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    save_enveloped_json_path_as::<T, T>(config, expected_kind, value)
}

/// Variant of [`save_enveloped_json_path`] allowing a borrowed serializable view
/// (`Value`) while validating existing files against `Expected`.
///
/// # Errors
///
/// Same failure modes as [`save_enveloped_json_path`].
pub fn save_enveloped_json_path_as<Expected: DeserializeOwned, Value: Serialize + ?Sized>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    value: &Value,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    save_enveloped_json_inner::<Expected, Value>(config, expected_kind, &[], value)
}

/// Write a v1 envelope while accepting explicit legacy kinds for replacement.
///
/// The new file is always written with `expected_kind`; legacy kinds only make
/// an existing compatible envelope safe to replace.
///
/// # Errors
///
/// Returns an error when the current file is unsafe to replace, the parent
/// directory cannot be created, serialization fails, or the durable write fails.
pub fn save_enveloped_json_path_accepting<T: Serialize + DeserializeOwned>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
    value: &T,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    save_enveloped_json_inner::<T, T>(config, expected_kind, accepted_legacy_kinds, value)
}

fn save_enveloped_json_inner<Expected: DeserializeOwned, Value: Serialize + ?Sized>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
    value: &Value,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    let preparation = prepare_enveloped_json_replacement_accepting::<Expected>(
        config,
        expected_kind,
        accepted_legacy_kinds,
    );
    if !preparation.replacement_allowed() {
        let detail = preparation
            .diagnostics
            .iter()
            .map(RecoveryDiagnostic::summary)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(RecoveryMetadataError::UnsafeReplacement {
            path: config.path.to_path_buf(),
            detail,
        });
    }

    let envelope = JsonEnvelopeRef::new(expected_kind, value);
    save_json_path(config.path, &envelope)?;
    Ok(preparation.diagnostics)
}

/// Check whether an existing path can be safely replaced by a v1 envelope.
#[must_use]
pub fn prepare_enveloped_json_replacement<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
) -> RecoveryLoad<()>
where
    T: DeserializeOwned,
{
    prepare_enveloped_json_replacement_accepting::<T>(config, expected_kind, &[])
}

/// Check whether an existing path can be safely replaced by a v1 envelope.
#[must_use]
pub fn prepare_enveloped_json_replacement_accepting<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
) -> RecoveryLoad<()>
where
    T: DeserializeOwned,
{
    match fs_metadata::path_status(config.path) {
        Ok(PathStatus::Missing) => RecoveryLoad {
            value: (),
            outcome: RecoveryLoadOutcome::MissingDefault,
            diagnostics: Vec::new(),
        },
        Ok(status @ (PathStatus::Directory | PathStatus::Other)) => default_after_problem(
            config,
            &RecoveryProblem::UnsupportedFileKind { status },
            None,
            |_| RecoveryRepair::Unavailable,
        ),
        Ok(PathStatus::File) => load_existing_enveloped_json_file_for_replacement::<T>(
            config,
            expected_kind,
            accepted_legacy_kinds,
        ),
        Err(error) => default_after_problem(
            config,
            &RecoveryProblem::Unreadable {
                detail: error.to_string(),
            },
            None,
            |_| RecoveryRepair::Unavailable,
        ),
    }
}

/// Validate an existing v1 envelope before allowing a save to replace it.
///
/// This uses the caller's concrete payload type instead of `serde_json::Value`
/// so correct-kind envelopes with damaged `data` still get preserved before a
/// v1 replacement is written.
fn load_existing_enveloped_json_file_for_replacement<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
) -> RecoveryLoad<()>
where
    T: DeserializeOwned,
{
    match fs_metadata::file_facts(config.path) {
        Ok(facts) if facts.byte_size > config.max_bytes.as_bytes() => {
            return default_after_problem(
                config,
                &RecoveryProblem::Oversized {
                    size_bytes: Bytes::from_bytes(facts.byte_size),
                    max_bytes: config.max_bytes,
                },
                None,
                |_| RecoveryRepair::Unavailable,
            );
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return RecoveryLoad {
                value: (),
                outcome: RecoveryLoadOutcome::MissingDefault,
                diagnostics: Vec::new(),
            };
        }
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                |_| RecoveryRepair::Unavailable,
            );
        }
    }

    let bytes = match fs_read::bytes(config.path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return RecoveryLoad {
                value: (),
                outcome: RecoveryLoadOutcome::MissingDefault,
                diagnostics: Vec::new(),
            };
        }
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                |_| RecoveryRepair::Unavailable,
            );
        }
    };

    match json_format::parse_v1_payload_accepting::<T>(&bytes, expected_kind, accepted_legacy_kinds)
    {
        Ok(_) => RecoveryLoad {
            value: (),
            outcome: RecoveryLoadOutcome::Loaded,
            diagnostics: Vec::new(),
        },
        Err(error) => {
            let problem = recovery_problem_from_json_format(error);
            default_after_problem(config, &problem, Some(&bytes), |_| {
                RecoveryRepair::Unavailable
            })
        }
    }
}
