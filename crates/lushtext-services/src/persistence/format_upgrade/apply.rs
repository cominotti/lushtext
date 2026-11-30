// SPDX-License-Identifier: GPL-3.0-or-later

//! Explicit write commands for format-upgrade plans.
//!
//! Inventory and planning remain read-only. This module is the only part of the
//! workflow that backs up, converts, removes, or writes app-owned metadata.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::filesystem::{WriteLabel, write as fs_write};
use crate::persistence::format_upgrade::backup::{
    BackupSession, FormatBackupError, FormatBackupManifest, read_preservable_item_bytes,
    remove_original_after_manifest,
};
use crate::persistence::format_upgrade::diagnostics::{FormatClassification, FormatItemPath};
use crate::persistence::format_upgrade::legacy::{ConverterRegistry, FormatConverterError};
use crate::persistence::format_upgrade::plan::{FormatPlan, FormatPlanAction};

/// Typed errors returned when applying a format-upgrade plan or Start Fresh action.
#[derive(Debug, thiserror::Error)]
pub enum FormatApplyError {
    /// `apply_plan` was called with a plan that contains no Convert actions.
    #[error("format-upgrade plan has no supported Convert action")]
    NoConvertActions,
    /// `start_fresh` was called with a plan that contains no items requiring preservation.
    #[error("format-upgrade plan has no item requiring Start Fresh preservation")]
    NoStartFreshActions,
    /// Creating or finishing the backup session failed.
    #[error(transparent)]
    Backup(#[from] FormatBackupError),
    /// Writing converted latest-format metadata failed.
    #[error("failed to write {}: {source}", path.display())]
    WriteConverted {
        /// Destination metadata file path.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
}

/// Typed item-level failure while converting a single upgradeable metadata file.
#[derive(Debug, thiserror::Error)]
enum FormatItemConvertError {
    #[error("{kind_label} is not JSON-convertible")]
    NotJsonConvertible { kind_label: &'static str },
    #[error("{relative_path} is not upgradeable")]
    NotUpgradeable { relative_path: String },
    #[error(transparent)]
    Backup(#[from] FormatBackupError),
    #[error(transparent)]
    Convert(#[from] FormatConverterError),
}

/// User action being applied to an actionable plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FormatApplyMode {
    /// Convert supported older metadata to the latest format.
    Convert,
    /// Preserve affected metadata and remove it from active app data.
    StartFresh,
}

/// Per-action outcome carried by [`FormatApplyOutcome`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatApplyAction {
    /// Converted supported older metadata files to the latest format.
    Convert {
        /// Number of latest-format writes completed.
        converted_count: usize,
    },
    /// Preserved affected metadata and removed it from active app data.
    StartFresh {
        /// Number of app-data items moved aside for Start Fresh.
        start_fresh_count: usize,
    },
}

/// Result of an explicit format-upgrade command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatApplyOutcome {
    /// User action that was applied alongside its affected-item count.
    pub action: FormatApplyAction,
    /// Backup manifest written before any replacement or removal.
    pub backup_manifest: Option<FormatBackupManifest>,
    /// Item-level failures that kept some data unchanged or retryable.
    pub failures: Vec<FormatApplyFailure>,
}

impl FormatApplyOutcome {
    /// Return whether the command completed without item-level failures.
    #[must_use]
    pub fn is_success(&self) -> bool {
        self.failures.is_empty()
    }

    /// Mode applied by this outcome.
    #[must_use]
    pub const fn mode(&self) -> FormatApplyMode {
        match self.action {
            FormatApplyAction::Convert { .. } => FormatApplyMode::Convert,
            FormatApplyAction::StartFresh { .. } => FormatApplyMode::StartFresh,
        }
    }

    /// Number of latest-format writes completed (always `0` for Start Fresh).
    #[must_use]
    pub const fn converted_count(&self) -> usize {
        match self.action {
            FormatApplyAction::Convert { converted_count } => converted_count,
            FormatApplyAction::StartFresh { .. } => 0,
        }
    }

    /// Number of app-data items moved aside for Start Fresh (always `0` for Convert).
    #[must_use]
    pub const fn start_fresh_count(&self) -> usize {
        match self.action {
            FormatApplyAction::Convert { .. } => 0,
            FormatApplyAction::StartFresh { start_fresh_count } => start_fresh_count,
        }
    }
}

/// Item-level failure from a conversion or preservation command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormatApplyFailure {
    /// App-data-relative path that failed.
    pub path: FormatItemPath,
    /// Failure detail kept for dialogs and logs.
    pub detail: String,
}

#[cfg(test)]
#[derive(Clone, Default)]
struct FormatApplyFailureSeams {
    backup_failure_paths: Vec<FormatItemPath>,
    write_failure_paths: Vec<FormatItemPath>,
    group_failure_paths: Vec<FormatItemPath>,
}

#[cfg(test)]
impl FormatApplyFailureSeams {
    fn should_fail_backup(&self, path: &FormatItemPath) -> bool {
        self.backup_failure_paths.iter().any(|item| item == path)
    }

    fn should_fail_write(&self, path: &FormatItemPath) -> bool {
        self.write_failure_paths.iter().any(|item| item == path)
    }

    fn should_fail_group(&self, path: &FormatItemPath) -> bool {
        self.group_failure_paths.iter().any(|item| item == path)
    }
}

/// Apply supported Convert actions with the production converter registry.
///
/// Performs blocking filesystem reads and durable writes; callers should run it
/// on a background thread. Every convertible item is copied into a backup
/// manifest before active metadata is replaced.
///
/// # Errors
///
/// Returns an error when the plan has no deterministic Convert action or when a
/// backup manifest cannot be created or written.
pub fn apply_plan(
    data_dir: &Path,
    plan: &FormatPlan,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    let registry = ConverterRegistry::production();
    apply_plan_with_registry(data_dir, plan, &registry)
}

/// Apply supported Convert actions with explicit converter knowledge.
///
/// # Errors
///
/// Returns an error when the plan has no deterministic Convert action or when a
/// backup manifest cannot be created or written.
pub(crate) fn apply_plan_with_registry(
    data_dir: &Path,
    plan: &FormatPlan,
    registry: &ConverterRegistry,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    apply_convert_impl(
        data_dir,
        plan,
        registry,
        #[cfg(test)]
        &FormatApplyFailureSeams::default(),
    )
}

/// Preserve actionable metadata and remove it from active app data.
///
/// Performs blocking filesystem work; callers should run it on a background
/// thread. Active app data is removed only after every affected item is copied
/// and the backup manifest is durable.
///
/// # Errors
///
/// Returns an error when no item requires preservation or when a backup
/// manifest cannot be created or written.
pub fn start_fresh(
    data_dir: &Path,
    plan: &FormatPlan,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    let registry = ConverterRegistry::production();
    start_fresh_with_registry(data_dir, plan, &registry)
}

/// Preserve actionable metadata using explicit converter knowledge.
///
/// The registry parameter keeps the signature parallel with conversion tests;
/// Start Fresh itself never calls converters.
///
/// # Errors
///
/// Returns an error when no item requires preservation or when a backup
/// manifest cannot be created or written.
pub(crate) fn start_fresh_with_registry(
    data_dir: &Path,
    plan: &FormatPlan,
    _registry: &ConverterRegistry,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    apply_start_fresh_impl(
        data_dir,
        plan,
        #[cfg(test)]
        &FormatApplyFailureSeams::default(),
    )
}

#[cfg(test)]
fn apply_plan_with_failure_seams_for_test(
    data_dir: &Path,
    plan: &FormatPlan,
    registry: &ConverterRegistry,
    seams: &FormatApplyFailureSeams,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    apply_convert_impl(data_dir, plan, registry, seams)
}

#[cfg(test)]
fn start_fresh_with_failure_seams_for_test(
    data_dir: &Path,
    plan: &FormatPlan,
    seams: &FormatApplyFailureSeams,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    apply_start_fresh_impl(data_dir, plan, seams)
}

fn apply_convert_impl(
    data_dir: &Path,
    plan: &FormatPlan,
    registry: &ConverterRegistry,
    #[cfg(test)] seams: &FormatApplyFailureSeams,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    let items = convert_items(plan);
    if items.is_empty() {
        return Err(FormatApplyError::NoConvertActions);
    }

    let mut backup = BackupSession::create(data_dir, "convert")?;
    let mut failures = Vec::new();
    for planned in items.iter().copied() {
        let item = &planned.item;
        #[cfg(test)]
        if seams.should_fail_backup(&item.path) {
            let detail = "test seam: backup failure".to_string();
            backup.record_failure(item, detail.clone());
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail,
            });
            continue;
        }
        if let Err(error) = backup.copy_item(data_dir, item) {
            let detail = error.to_string();
            backup.record_failure(item, detail.clone());
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail,
            });
        }
    }

    // Replacement only starts after every actionable item has preservation
    // evidence. This conservative rule also protects guarded groups.
    if !failures.is_empty() {
        let manifest = backup.finish(data_dir)?;
        return Ok(FormatApplyOutcome {
            action: FormatApplyAction::Convert { converted_count: 0 },
            backup_manifest: Some(manifest),
            failures,
        });
    }

    #[cfg(test)]
    if let Some(group_failure) = items
        .iter()
        .find(|planned| seams.should_fail_group(&planned.item.path))
    {
        let detail = "test seam: grouped-item failure after backup".to_string();
        failures.push(FormatApplyFailure {
            path: group_failure.item.path.clone(),
            detail,
        });
        let manifest = backup.finish(data_dir)?;
        return Ok(FormatApplyOutcome {
            action: FormatApplyAction::Convert { converted_count: 0 },
            backup_manifest: Some(manifest),
            failures,
        });
    }

    let manifest = backup.finish(data_dir)?;
    let mut converted_count = 0;
    for planned in items.iter().copied() {
        let item = &planned.item;
        #[cfg(test)]
        if seams.should_fail_write(&item.path) {
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail: "test seam: write failure".to_string(),
            });
            continue;
        }
        match convert_item(planned, registry) {
            Ok(bytes) => {
                fs_write::atomic_replace(
                    &item.absolute_path,
                    WriteLabel::FORMAT_UPGRADE_CONVERT,
                    &bytes,
                )
                .map_err(fs_write::DurableWriteError::into_io_error)
                .map_err(|source| FormatApplyError::WriteConverted {
                    path: item.absolute_path.clone(),
                    source,
                })?;
                converted_count += 1;
            }
            Err(error) => failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail: error.to_string(),
            }),
        }
    }

    Ok(FormatApplyOutcome {
        action: FormatApplyAction::Convert { converted_count },
        backup_manifest: Some(manifest),
        failures,
    })
}

fn apply_start_fresh_impl(
    data_dir: &Path,
    plan: &FormatPlan,
    #[cfg(test)] seams: &FormatApplyFailureSeams,
) -> Result<FormatApplyOutcome, FormatApplyError> {
    let items = preservation_items(plan);
    if items.is_empty() {
        return Err(FormatApplyError::NoStartFreshActions);
    }

    let mut backup = BackupSession::create(data_dir, "start-fresh")?;
    let mut failures = Vec::new();
    let mut copied_items = Vec::new();
    for planned in items.iter().copied() {
        let item = &planned.item;
        #[cfg(test)]
        if seams.should_fail_backup(&item.path) {
            let detail = "test seam: backup failure".to_string();
            backup.record_failure(item, detail.clone());
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail,
            });
            continue;
        }
        #[cfg(test)]
        if seams.should_fail_group(&item.path) {
            let detail = "test seam: grouped-item failure before Start Fresh move".to_string();
            backup.record_failure(item, detail.clone());
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail,
            });
            continue;
        }
        match backup.copy_item(data_dir, item) {
            Ok(()) => copied_items.push(planned),
            Err(error) => {
                let detail = error.to_string();
                backup.record_failure(item, detail.clone());
                failures.push(FormatApplyFailure {
                    path: item.path.clone(),
                    detail,
                });
            }
        }
    }

    if !failures.is_empty() {
        // Do not remove any active file unless every planned preservation copy
        // succeeds; partial preservation would split dependent metadata across
        // active and backup storage.
        let manifest = backup.finish(data_dir)?;
        return Ok(FormatApplyOutcome {
            action: FormatApplyAction::StartFresh {
                start_fresh_count: 0,
            },
            backup_manifest: Some(manifest),
            failures,
        });
    }

    let manifest = backup.finish(data_dir)?;
    let mut removed = 0;
    for planned in copied_items {
        let item = &planned.item;
        #[cfg(test)]
        if seams.should_fail_write(&item.path) {
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail: "test seam: remove failure".to_string(),
            });
            continue;
        }
        match remove_original_after_manifest(item) {
            Ok(()) => removed += 1,
            Err(error) => failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail: error.to_string(),
            }),
        }
    }

    Ok(FormatApplyOutcome {
        action: FormatApplyAction::StartFresh {
            start_fresh_count: removed,
        },
        backup_manifest: Some(manifest),
        failures,
    })
}

fn convert_items(plan: &FormatPlan) -> Vec<&super::plan::FormatPlannedItem> {
    plan.actions()
        .filter(|planned| matches!(planned.action, FormatPlanAction::ConvertToLatest { .. }))
        .collect()
}

fn preservation_items(plan: &FormatPlan) -> Vec<&super::plan::FormatPlannedItem> {
    plan.actions()
        .filter(|planned| {
            planned.item.classification.needs_preservation()
                || matches!(planned.action, FormatPlanAction::StartFreshOnly)
        })
        .collect()
}

fn convert_item(
    planned: &super::plan::FormatPlannedItem,
    registry: &ConverterRegistry,
) -> Result<Vec<u8>, FormatItemConvertError> {
    let Some(kind) = planned.item.kind.json_kind() else {
        return Err(FormatItemConvertError::NotJsonConvertible {
            kind_label: planned.item.kind.label(),
        });
    };
    let FormatClassification::Upgradeable { from_version, .. } = planned.item.classification else {
        return Err(FormatItemConvertError::NotUpgradeable {
            relative_path: planned.item.path.display(),
        });
    };
    let bytes = read_preservable_item_bytes(&planned.item)?;
    registry
        .convert(kind, from_version, &bytes)
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::filesystem::{fixture, metadata as fs_metadata};
    use crate::persistence::format_upgrade::FormatScanBounds;
    use crate::persistence::format_upgrade::inventory::scan_with_registry;
    use crate::persistence::format_upgrade::plan::build_plan_with_registry;
    use crate::persistence::json_format::KIND_SESSION;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    fn write_json(path: &Path, value: &serde_json::Value) {
        fixture::write_text(path, &serde_json::to_string_pretty(&value).expect("json"));
    }

    fn convert_session_v0_to_v1(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
        Ok(serde_json::to_vec_pretty(
            &json!({"kind": KIND_SESSION, "version": 1, "data": {"tabs": []}}),
        )?)
    }

    fn upgradeable_plan(dir: &TempDir) -> (FormatPlan, ConverterRegistry) {
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 0, "data": {"tabs": []}}),
        );
        let registry = ConverterRegistry::production().with_converter(
            KIND_SESSION,
            0,
            1,
            convert_session_v0_to_v1,
        );
        let inventory = scan_with_registry(dir.path(), FormatScanBounds::default(), &registry);
        (build_plan_with_registry(&inventory, &registry), registry)
    }

    #[test]
    fn convert_backs_up_before_replacing_original() {
        let dir = TempDir::new().expect("temp dir");
        let (plan, registry) = upgradeable_plan(&dir);

        let outcome = apply_plan_with_registry(dir.path(), &plan, &registry).expect("apply");

        assert!(outcome.is_success());
        assert_eq!(outcome.converted_count(), 1);
        let saved = fixture::read_text(&dir.path().join("session.json"));
        assert!(saved.contains(r#""version": 1"#));
        let manifest = outcome.backup_manifest.expect("manifest");
        let record = manifest.records.first().expect("record");
        let backup_path = dir
            .path()
            .join(record.backup_relative_path().expect("backup path"));
        let backup = fixture::read_text(&backup_path);
        assert!(backup.contains(r#""version": 0"#));
    }

    #[test]
    fn backup_failure_prevents_any_replacement_write() {
        let dir = TempDir::new().expect("temp dir");
        let (plan, registry) = upgradeable_plan(&dir);
        let session_path = FormatItemPath::from_relative("session.json");
        let seams = FormatApplyFailureSeams {
            backup_failure_paths: vec![session_path],
            ..Default::default()
        };

        let outcome = apply_plan_with_failure_seams_for_test(dir.path(), &plan, &registry, &seams)
            .expect("apply");

        assert!(!outcome.is_success());
        assert_eq!(outcome.converted_count(), 0);
        let saved = fixture::read_text(&dir.path().join("session.json"));
        assert!(saved.contains(r#""version": 0"#));
    }

    #[test]
    fn grouped_failure_after_backup_prevents_replacement_write() {
        let dir = TempDir::new().expect("temp dir");
        let (plan, registry) = upgradeable_plan(&dir);
        let session_path = FormatItemPath::from_relative("session.json");
        let seams = FormatApplyFailureSeams {
            group_failure_paths: vec![session_path],
            ..Default::default()
        };

        let outcome = apply_plan_with_failure_seams_for_test(dir.path(), &plan, &registry, &seams)
            .expect("apply");

        assert!(!outcome.is_success());
        assert_eq!(outcome.converted_count(), 0);
        let saved = fixture::read_text(&dir.path().join("session.json"));
        assert!(saved.contains(r#""version": 0"#));
        let manifest = outcome.backup_manifest.expect("manifest");
        assert_eq!(manifest.records[0].outcome.result_str(), "copied-to-backup");
    }

    #[test]
    fn write_failure_leaves_backup_and_original_retryable() {
        let dir = TempDir::new().expect("temp dir");
        let (plan, registry) = upgradeable_plan(&dir);
        let session_path = FormatItemPath::from_relative("session.json");
        let seams = FormatApplyFailureSeams {
            write_failure_paths: vec![session_path],
            ..Default::default()
        };

        let outcome = apply_plan_with_failure_seams_for_test(dir.path(), &plan, &registry, &seams)
            .expect("apply");

        assert!(!outcome.is_success());
        assert_eq!(outcome.converted_count(), 0);
        let saved = fixture::read_text(&dir.path().join("session.json"));
        assert!(saved.contains(r#""version": 0"#));
        assert!(outcome.backup_manifest.is_some());
    }

    #[test]
    fn start_fresh_moves_future_metadata_before_startup_defaults() {
        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tabs": []}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = crate::persistence::format_upgrade::build_plan(&inventory);

        let outcome = start_fresh(dir.path(), &plan).expect("start fresh");

        assert!(outcome.is_success());
        assert_eq!(outcome.start_fresh_count(), 1);
        assert!(!fs_metadata::exists(&dir.path().join("session.json")));
        let manifest = outcome.backup_manifest.expect("manifest");
        let record = manifest.records.first().expect("record");
        assert_eq!(record.outcome.result_str(), "copied-to-backup");
    }

    #[test]
    fn start_fresh_failure_seam_preserves_original_in_place() {
        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tabs": []}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = crate::persistence::format_upgrade::build_plan(&inventory);
        let seams = FormatApplyFailureSeams {
            backup_failure_paths: vec![FormatItemPath::from_relative("session.json")],
            ..Default::default()
        };

        let outcome = start_fresh_with_failure_seams_for_test(dir.path(), &plan, &seams)
            .expect("start fresh");

        assert!(!outcome.is_success());
        assert!(fs_metadata::exists(&dir.path().join("session.json")));
        assert_eq!(outcome.start_fresh_count(), 0);
    }

    #[test]
    fn start_fresh_preserves_dependent_draft_bodies_with_future_session() {
        let dir = TempDir::new().expect("temp dir");
        fixture::create_dir_all(&dir.path().join("drafts"));
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tabs": []}}),
        );
        fixture::write_text(&dir.path().join("drafts/body.draft"), "unsaved body");
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = crate::persistence::format_upgrade::build_plan(&inventory);

        let outcome = start_fresh(dir.path(), &plan).expect("start fresh");

        assert!(outcome.is_success());
        assert_eq!(outcome.start_fresh_count(), 2);
        assert!(!fs_metadata::exists(&dir.path().join("session.json")));
        assert!(!fs_metadata::exists(&dir.path().join("drafts/body.draft")));
        let manifest = outcome.backup_manifest.expect("manifest");
        assert!(manifest.records.iter().any(|record| {
            record.original_relative_path == "drafts/body.draft"
                && record.outcome.result_str() == "copied-to-backup"
        }));
    }

    #[test]
    fn oversized_preservation_item_keeps_all_originals_retryable() {
        let dir = TempDir::new().expect("temp dir");
        fixture::create_dir_all(&dir.path().join("drafts"));
        write_json(
            &dir.path().join("session.json"),
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tabs": []}}),
        );
        let draft_path = dir.path().join("drafts/huge.draft");
        fixture::write_repeated_bytes(
            &draft_path,
            b"x",
            crate::persistence::recovery_metadata::DEFAULT_MAX_METADATA_BYTES + 1,
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = crate::persistence::format_upgrade::build_plan(&inventory);

        let outcome = start_fresh(dir.path(), &plan).expect("start fresh");

        assert!(!outcome.is_success());
        assert_eq!(outcome.start_fresh_count(), 0);
        assert!(fs_metadata::exists(&dir.path().join("session.json")));
        assert!(fs_metadata::exists(&draft_path));
        assert!(outcome.failures.iter().any(|failure| {
            failure.path.relative() == Path::new("drafts/huge.draft")
                && failure.detail.contains("backup limit")
        }));
    }

    #[test]
    fn empty_plans_return_structured_apply_errors() {
        let dir = TempDir::new().expect("temp dir");
        let empty = FormatPlan { groups: Vec::new() };

        assert!(matches!(
            apply_plan(dir.path(), &empty),
            Err(FormatApplyError::NoConvertActions)
        ));
        assert!(matches!(
            start_fresh(dir.path(), &empty),
            Err(FormatApplyError::NoStartFreshActions)
        ));
    }
}
