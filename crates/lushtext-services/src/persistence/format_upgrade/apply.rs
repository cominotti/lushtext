// SPDX-License-Identifier: GPL-3.0-or-later

//! Explicit write commands for format-upgrade plans.
//!
//! Inventory and planning remain read-only. This module is the only part of the
//! workflow that backs up, converts, removes, or writes app-owned metadata.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::filesystem::{WriteLabel, write as fs_write};
use crate::persistence::format_upgrade::backup::{
    BackupSession, FormatBackupError, FormatBackupManifest, read_preservable_item_bytes,
    remove_original_after_manifest_under_guard,
};
use crate::persistence::format_upgrade::diagnostics::{
    FormatClassification, FormatItemPath, FormatMetadataKind,
};
use crate::persistence::format_upgrade::legacy::{ConverterRegistry, FormatConverterError};
use crate::persistence::format_upgrade::plan::{
    self, FormatPlan, FormatPlanAction, FormatPlanGroupKind, FormatPlannedItem,
};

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
}

/// Typed item-level failure while converting a single upgradeable metadata file.
#[derive(Debug, thiserror::Error)]
enum FormatItemConvertError {
    #[error("{kind_label} is not JSON-convertible")]
    NotJsonConvertible { kind_label: &'static str },
    #[error("{relative_path} is not upgradeable")]
    NotUpgradeable { relative_path: String },
    #[error("{kind_label} converter produced an invalid latest envelope: {detail}")]
    InvalidConvertedEnvelope {
        kind_label: &'static str,
        detail: String,
    },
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
    /// App-data-relative path of the durable backup manifest (`M-6`).
    pub backup_manifest_path: Option<FormatItemPath>,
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

struct AcquiredTargetGuards {
    _guards: Vec<fs_write::TargetWriteGuard>,
    guard_failures: BTreeMap<FormatItemPath, String>,
}

/// Acquire sorted, deduplicated [`fs_write::TargetWriteGuard`]s across every target
/// item so concurrent in-process writers cannot interleave between check, backup
/// copy, and write/unlink (`M-7`).
fn acquire_target_guards(items: &[&FormatPlannedItem]) -> AcquiredTargetGuards {
    let mut identities = BTreeMap::<PathBuf, fs_write::WriteTargetIdentity>::new();
    let mut guard_failures = BTreeMap::new();
    for planned in items {
        match fs_write::resolve_target_identity(&planned.item.absolute_path) {
            Ok(identity) => {
                identities
                    .entry(identity.as_path().to_path_buf())
                    .or_insert(identity);
            }
            Err(error) => {
                guard_failures.insert(
                    planned.item.path.clone(),
                    format!(
                        "failed to resolve write guard for {}: {error}",
                        planned.item.absolute_path.display()
                    ),
                );
            }
        }
    }
    let guards = identities
        .into_values()
        .map(fs_write::TargetWriteGuard::from_identity)
        .collect();
    AcquiredTargetGuards {
        _guards: guards,
        guard_failures,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum ApplyBatchKey {
    GuardedSessionAndDrafts,
    GuardedReplaceUndo,
    Independent(FormatMetadataKind),
}

fn apply_batch_key(kind: FormatPlanGroupKind, metadata_kind: FormatMetadataKind) -> ApplyBatchKey {
    match (kind, metadata_kind) {
        (
            FormatPlanGroupKind::Guarded,
            FormatMetadataKind::Session
            | FormatMetadataKind::DraftManifest
            | FormatMetadataKind::DraftBody,
        ) => ApplyBatchKey::GuardedSessionAndDrafts,
        (
            FormatPlanGroupKind::Guarded,
            FormatMetadataKind::ReplaceUndoManifest
            | FormatMetadataKind::ReplaceUndoEntry
            | FormatMetadataKind::ReplaceUndoStreamEntry
            | FormatMetadataKind::ReplaceUndoBody
            | FormatMetadataKind::ReplaceUndoCleanupMarker,
        ) => ApplyBatchKey::GuardedReplaceUndo,
        _ => ApplyBatchKey::Independent(metadata_kind),
    }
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

    let acquired = acquire_target_guards(&items);
    let mut backup = BackupSession::create(data_dir, "convert")?;
    let mut failures = Vec::new();
    for planned in items.iter().copied() {
        let item = &planned.item;
        if let Some(detail) = acquired.guard_failures.get(&item.path) {
            backup.record_failure(item, detail.clone());
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail: detail.clone(),
            });
            continue;
        }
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
        let backup_result = backup.finish(data_dir)?;
        return Ok(FormatApplyOutcome {
            action: FormatApplyAction::Convert { converted_count: 0 },
            backup_manifest: Some(backup_result.manifest),
            backup_manifest_path: Some(backup_result.manifest_relative_path),
            failures,
        });
    }

    let backup_result = backup.finish(data_dir)?;
    let mut converted_count = 0;

    // Coalesce dependent cross-kind Guarded items (e.g., Session + DraftManifest,
    // ReplaceUndoManifest + entries) into cohesive atomic batches before any disk
    // replacement write begins (`M-10`).
    let mut batches: BTreeMap<ApplyBatchKey, (FormatPlanGroupKind, Vec<&FormatPlannedItem>)> =
        BTreeMap::new();
    for group in &plan.groups {
        let key = apply_batch_key(group.kind, group.metadata_kind);
        for planned in group
            .actions
            .iter()
            .filter(|planned| matches!(planned.action, FormatPlanAction::ConvertToLatest { .. }))
        {
            let entry = batches
                .entry(key)
                .or_insert_with(|| (group.kind, Vec::new()));
            entry.1.push(planned);
        }
    }

    for (batch_kind, group_items) in batches.into_values() {
        // Stage and validate every member in memory before any disk replacement
        // write runs for the group (`M-10`).
        let mut staged = Vec::with_capacity(group_items.len());
        for planned in group_items {
            #[cfg(test)]
            if seams.should_fail_group(&planned.item.path) {
                staged.push((
                    planned,
                    Err("test seam: grouped-item failure after backup".to_string()),
                ));
                continue;
            }
            let result =
                convert_and_validate_item(planned, registry).map_err(|error| error.to_string());
            staged.push((planned, result));
        }

        let group_status = if staged.iter().all(|(_, result)| result.is_ok()) {
            plan::policy::GroupStagingStatus::AllConverted
        } else {
            plan::policy::GroupStagingStatus::Incomplete
        };
        for (planned, result) in staged {
            let item = &planned.item;
            let item_status = if result.is_ok() {
                plan::policy::ItemConversionStatus::Converted
            } else {
                plan::policy::ItemConversionStatus::Failed
            };
            if plan::policy::staged_group_write_allowed(batch_kind, group_status, item_status) {
                let Ok(bytes) = result else {
                    continue;
                };
                #[cfg(test)]
                if seams.should_fail_write(&item.path) {
                    failures.push(FormatApplyFailure {
                        path: item.path.clone(),
                        detail: "test seam: write failure".to_string(),
                    });
                    continue;
                }
                // Record write errors rather than `?`-returning so partial
                // conversions retain `converted_count`, `failures`, and
                // `backup_manifest_path` (`M-6`).
                match fs_write::atomic_replace(
                    &item.absolute_path,
                    WriteLabel::FORMAT_UPGRADE_CONVERT,
                    &bytes,
                ) {
                    Ok(()) => converted_count += 1,
                    Err(error) => failures.push(FormatApplyFailure {
                        path: item.path.clone(),
                        detail: error.into_io_error().to_string(),
                    }),
                }
            } else if let Err(detail) = result {
                failures.push(FormatApplyFailure {
                    path: item.path.clone(),
                    detail,
                });
            }
        }
    }

    let _disposition = plan::policy::decide_staged_apply_disposition(true, failures.len());
    Ok(FormatApplyOutcome {
        action: FormatApplyAction::Convert { converted_count },
        backup_manifest: Some(backup_result.manifest),
        backup_manifest_path: Some(backup_result.manifest_relative_path),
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

    // Hold TargetWriteGuard across check -> backup copy -> manifest -> remove (`M-7`),
    // driving the Kani-verified `StartFreshProtocolState` transition sequence.
    let mut sf_state = plan::policy::StartFreshProtocolState::default();
    let acquired = acquire_target_guards(&items);
    if acquired.guard_failures.is_empty() {
        sf_state = plan::policy::step_start_fresh_protocol(
            sf_state,
            plan::policy::StartFreshStep::AcquireGuards,
        );
    }
    let mut backup = BackupSession::create(data_dir, "start-fresh")?;
    let mut failures = Vec::new();
    let mut copied_items = Vec::new();
    for planned in items.iter().copied() {
        let item = &planned.item;
        if let Some(detail) = acquired.guard_failures.get(&item.path) {
            backup.record_failure(item, detail.clone());
            failures.push(FormatApplyFailure {
                path: item.path.clone(),
                detail: detail.clone(),
            });
            continue;
        }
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

    sf_state = plan::policy::step_start_fresh_protocol(
        sf_state,
        plan::policy::StartFreshStep::CheckAndCopyAll {
            unchanged: failures.is_empty(),
        },
    );
    if !failures.is_empty() || !sf_state.all_copied() {
        // Do not remove any active file unless every planned preservation copy
        // succeeds; partial preservation would split dependent metadata across
        // active and backup storage.
        let backup_result = backup.finish(data_dir)?;
        let _sf_done = plan::policy::step_start_fresh_protocol(
            sf_state,
            plan::policy::StartFreshStep::ReleaseGuards,
        );
        return Ok(FormatApplyOutcome {
            action: FormatApplyAction::StartFresh {
                start_fresh_count: 0,
            },
            backup_manifest: Some(backup_result.manifest),
            backup_manifest_path: Some(backup_result.manifest_relative_path),
            failures,
        });
    }

    let backup_result = backup.finish(data_dir)?;
    sf_state = plan::policy::step_start_fresh_protocol(
        sf_state,
        plan::policy::StartFreshStep::FinishManifest,
    );
    let mut removed = 0;
    let mut removed_targets: HashSet<PathBuf> = HashSet::new();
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
        if !removed_targets.insert(item.absolute_path.clone()) {
            continue;
        }
        match remove_original_after_manifest_under_guard(item) {
            Ok(()) => {
                sf_state = plan::policy::step_start_fresh_protocol(
                    sf_state,
                    plan::policy::StartFreshStep::RemoveCopiedOriginal {
                        still_unchanged: true,
                    },
                );
                removed += 1;
            }
            Err(error) => {
                sf_state = plan::policy::step_start_fresh_protocol(
                    sf_state,
                    plan::policy::StartFreshStep::RemoveCopiedOriginal {
                        still_unchanged: false,
                    },
                );
                failures.push(FormatApplyFailure {
                    path: item.path.clone(),
                    detail: error.to_string(),
                });
            }
        }
    }
    let _sf_done = plan::policy::step_start_fresh_protocol(
        sf_state,
        plan::policy::StartFreshStep::ReleaseGuards,
    );

    Ok(FormatApplyOutcome {
        action: FormatApplyAction::StartFresh {
            start_fresh_count: removed,
        },
        backup_manifest: Some(backup_result.manifest),
        backup_manifest_path: Some(backup_result.manifest_relative_path),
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

fn convert_and_validate_item(
    planned: &FormatPlannedItem,
    registry: &ConverterRegistry,
) -> Result<Vec<u8>, FormatItemConvertError> {
    let Some(kind) = planned.item.kind.json_kind() else {
        return Err(FormatItemConvertError::NotJsonConvertible {
            kind_label: planned.item.kind.label(),
        });
    };
    let FormatClassification::Upgradeable {
        from_version,
        to_version,
    } = planned.item.classification
    else {
        return Err(FormatItemConvertError::NotUpgradeable {
            relative_path: planned.item.path.display(),
        });
    };
    let bytes = read_preservable_item_bytes(&planned.item)?;
    let converted = registry.convert(kind, from_version, &bytes)?;
    validate_converted_envelope(kind, to_version, planned.item.kind.label(), &converted)?;
    Ok(converted)
}

fn validate_converted_envelope(
    expected_kind: &'static str,
    expected_version: u32,
    kind_label: &'static str,
    bytes: &[u8],
) -> Result<(), FormatItemConvertError> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| {
        FormatItemConvertError::InvalidConvertedEnvelope {
            kind_label,
            detail: error.to_string(),
        }
    })?;
    let Some(object) = value.as_object() else {
        return Err(FormatItemConvertError::InvalidConvertedEnvelope {
            kind_label,
            detail: "expected JSON object envelope".to_string(),
        });
    };
    let found_kind = object.get("kind").and_then(serde_json::Value::as_str);
    if found_kind != Some(expected_kind) {
        return Err(FormatItemConvertError::InvalidConvertedEnvelope {
            kind_label,
            detail: format!("expected kind {expected_kind}, found {found_kind:?}"),
        });
    }
    let found_version = object.get("version").and_then(serde_json::Value::as_u64);
    if found_version != Some(u64::from(expected_version)) {
        return Err(FormatItemConvertError::InvalidConvertedEnvelope {
            kind_label,
            detail: format!("expected version {expected_version}, found {found_version:?}"),
        });
    }
    if !object.contains_key("data") {
        return Err(FormatItemConvertError::InvalidConvertedEnvelope {
            kind_label,
            detail: "missing data payload".to_string(),
        });
    }
    Ok(())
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
        let empty = FormatPlan {
            groups: Vec::new(),
            diagnostics: Vec::new(),
        };

        assert!(matches!(
            apply_plan(dir.path(), &empty),
            Err(FormatApplyError::NoConvertActions)
        ));
        assert!(matches!(
            start_fresh(dir.path(), &empty),
            Err(FormatApplyError::NoStartFreshActions)
        ));
    }

    #[test]
    fn partial_convert_write_failure_returns_backup_manifest_and_converted_count() {
        use crate::filesystem::backend_tap::{
            self as tap, Address, Injected, ProtocolKind, TapPlan,
        };
        use crate::persistence::json_format::{KIND_SAVED_SEARCHES, KIND_WORKSPACE_STATE};

        fn convert_ws(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            Ok(serde_json::to_vec_pretty(&json!({
                "kind": KIND_WORKSPACE_STATE,
                "version": 1,
                "data": {"current_scope": {"kind": "all"}, "workspaces": []}
            }))?)
        }
        fn convert_saved(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            Ok(serde_json::to_vec_pretty(&json!({
                "kind": KIND_SAVED_SEARCHES,
                "version": 1,
                "data": []
            }))?)
        }

        let dir = TempDir::new().expect("temp dir");
        write_json(
            &dir.path().join("workspaces.json"),
            &json!({"kind": KIND_WORKSPACE_STATE, "version": 0, "data": {}}),
        );
        write_json(
            &dir.path().join("saved-searches.json"),
            &json!({"kind": KIND_SAVED_SEARCHES, "version": 0, "data": []}),
        );
        let registry = ConverterRegistry::production()
            .with_converter(KIND_WORKSPACE_STATE, 0, 1, convert_ws)
            .with_converter(KIND_SAVED_SEARCHES, 0, 1, convert_saved);
        let inventory = scan_with_registry(dir.path(), FormatScanBounds::default(), &registry);
        let plan = build_plan_with_registry(&inventory, &registry);

        // Fail the second Convert atomic_replace write via backend_tap:
        // runs 0,1 = backup items; run 2 = manifest; run 3 = first convert write (workspaces.json);
        // run 4 = second convert write (saved-searches.json).
        let tap_plan = TapPlan::record().inject(
            Address::Protocol {
                kind: ProtocolKind::Write,
                run: 4,
                ordinal: 0,
                call: 0,
            },
            Injected::FAIL,
        );
        let tap_guard = tap::install(tap_plan);
        let outcome = apply_plan_with_registry(dir.path(), &plan, &registry)
            .expect("partial write failure must return FormatApplyOutcome instead of Err");
        let _trace = tap_guard.finish();

        assert!(!outcome.is_success());
        assert_eq!(outcome.converted_count(), 1);
        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(
            outcome.failures[0].path.relative(),
            Path::new("saved-searches.json")
        );
        assert!(outcome.backup_manifest.is_some());
        assert!(
            outcome
                .backup_manifest_path
                .as_ref()
                .is_some_and(|p| p.display().ends_with("manifest.json"))
        );
        assert!(
            fixture::read_text(&dir.path().join("workspaces.json")).contains(r#""version": 1"#)
        );
        assert!(
            fixture::read_text(&dir.path().join("saved-searches.json")).contains(r#""version": 0"#)
        );
    }

    #[test]
    fn guarded_group_conversion_error_prevents_partial_group_writes() {
        use crate::persistence::json_format::KIND_REPLACE_UNDO_STREAM_ENTRY;

        fn convert_stream_entry(bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            let value: serde_json::Value = serde_json::from_slice(bytes)?;
            if value["data"]["fail"].as_bool() == Some(true) {
                return Err(std::io::Error::other("synthetic group conversion failure").into());
            }
            Ok(serde_json::to_vec_pretty(&json!({
                "kind": KIND_REPLACE_UNDO_STREAM_ENTRY,
                "version": 1,
                "data": value["data"]
            }))?)
        }

        let dir = TempDir::new().expect("temp dir");
        let journal = dir.path().join("replace-backup-journal");
        fixture::create_dir_all(&journal);
        let entry1 = journal.join("entry-1.json");
        let entry2 = journal.join("entry-2.json");
        write_json(
            &entry1,
            &json!({"kind": KIND_REPLACE_UNDO_STREAM_ENTRY, "version": 0, "data": {"fail": false}}),
        );
        write_json(
            &entry2,
            &json!({"kind": KIND_REPLACE_UNDO_STREAM_ENTRY, "version": 0, "data": {"fail": true}}),
        );
        let registry = ConverterRegistry::production().with_converter(
            KIND_REPLACE_UNDO_STREAM_ENTRY,
            0,
            1,
            convert_stream_entry,
        );
        let inventory = scan_with_registry(dir.path(), FormatScanBounds::default(), &registry);
        let plan = build_plan_with_registry(&inventory, &registry);

        let outcome = apply_plan_with_registry(dir.path(), &plan, &registry).expect("outcome");

        assert!(!outcome.is_success());
        assert_eq!(outcome.converted_count(), 0);
        assert!(fixture::read_text(&entry1).contains(r#""version": 0"#));
        assert!(fixture::read_text(&entry2).contains(r#""version": 0"#));
    }

    #[test]
    fn cross_kind_guarded_group_conversion_error_prevents_partial_writes() {
        use crate::persistence::json_format::{KIND_DRAFT_MANIFEST, KIND_SESSION};

        fn convert_session_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            Ok(serde_json::to_vec_pretty(&json!({
                "kind": KIND_SESSION,
                "version": 1,
                "data": {"tabs": []}
            }))?)
        }

        fn fail_draft_manifest_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
            Err(std::io::Error::other("synthetic draft manifest failure").into())
        }

        let dir = TempDir::new().expect("temp dir");
        let session_path = dir.path().join("session.json");
        let drafts_dir = dir.path().join("drafts");
        fixture::create_dir_all(&drafts_dir);
        let manifest_path = drafts_dir.join("manifest.json");
        write_json(
            &session_path,
            &json!({"kind": KIND_SESSION, "version": 0, "data": {"tabs": []}}),
        );
        write_json(
            &manifest_path,
            &json!({"kind": KIND_DRAFT_MANIFEST, "version": 0, "data": {"drafts": []}}),
        );

        let registry = ConverterRegistry::production()
            .with_converter(KIND_SESSION, 0, 1, convert_session_v0)
            .with_converter(KIND_DRAFT_MANIFEST, 0, 1, fail_draft_manifest_v0);
        let inventory = scan_with_registry(dir.path(), FormatScanBounds::default(), &registry);
        let plan = build_plan_with_registry(&inventory, &registry);

        let outcome = apply_plan_with_registry(dir.path(), &plan, &registry).expect("outcome");

        assert!(!outcome.is_success());
        assert_eq!(outcome.converted_count(), 0);
        assert_eq!(outcome.failures.len(), 1);
        assert!(fixture::read_text(&session_path).contains(r#""version": 0"#));
        assert!(fixture::read_text(&manifest_path).contains(r#""version": 0"#));
    }

    #[test]
    fn start_fresh_holds_target_write_guard_during_backup_to_remove_window() {
        use crate::filesystem::backend_tap::{self as tap, ActionAt, ProtocolKind, TapPlan};

        let dir = TempDir::new().expect("temp dir");
        let session_path = dir.path().join("session.json");
        write_json(
            &session_path,
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tabs": []}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = crate::persistence::format_upgrade::build_plan(&inventory);

        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (proceed_tx, proceed_rx) = std::sync::mpsc::channel();
        let path_for_thread = session_path;

        // Pause right before BackupSession::finish writes manifest.json (run 1 of ProtocolKind::Write):
        // Start Fresh has already copied session.json and has not yet removed it.
        let data_dir = dir.path().to_path_buf();
        let runner = std::thread::spawn(move || {
            let tap_plan = TapPlan::record().before_action(
                ActionAt::Ordinal {
                    kind: ProtocolKind::Write,
                    run: 1,
                    ordinal: 0,
                },
                move || {
                    entered_tx.send(()).expect("signal paused in start_fresh");
                    proceed_rx.recv().expect("resume start_fresh");
                },
            );
            let guard = tap::install(tap_plan);
            let res = start_fresh(&data_dir, &plan);
            let _trace = guard.finish();
            res
        });

        entered_rx
            .recv()
            .expect("start_fresh reached manifest write");

        let (writer_done_tx, writer_done_rx) = std::sync::mpsc::channel();
        let writer = std::thread::spawn(move || {
            let _target_guard =
                fs_write::TargetWriteGuard::acquire(&path_for_thread).expect("acquire guard");
            writer_done_tx.send(()).expect("writer acquired guard");
        });

        // A concurrent writer taking TargetWriteGuard MUST block while Start Fresh spans check->copy->remove.
        let blocked = writer_done_rx
            .recv_timeout(std::time::Duration::from_millis(120))
            .is_err();
        proceed_tx.send(()).expect("unblock start_fresh");
        writer.join().expect("writer joins");
        let outcome = runner.join().expect("runner joins").expect("start_fresh");
        assert!(
            blocked,
            "TargetWriteGuard must remain held across Start Fresh check->copy->remove"
        );
        assert!(outcome.is_success());
    }

    #[test]
    fn start_fresh_refuses_to_delete_concurrently_replaced_same_size_bytes() {
        let dir = TempDir::new().expect("temp dir");
        let session_path = dir.path().join("session.json");
        write_json(
            &session_path,
            &json!({"kind": KIND_SESSION, "version": 2, "data": {"tag": "a"}}),
        );
        let inventory = crate::persistence::format_upgrade::scan(dir.path());
        let plan = crate::persistence::format_upgrade::build_plan(&inventory);

        // Concurrent atomic replace writes same byte length in the same second,
        // changing FileIdentity (and subsecond FileTimestamp).
        let replacement = serde_json::to_vec_pretty(&json!({
            "kind": KIND_SESSION,
            "version": 2,
            "data": {"tag": "b"}
        }))
        .expect("json");
        fs_write::atomic_replace(&session_path, WriteLabel::JSON, &replacement)
            .expect("concurrent replace");

        let outcome = start_fresh(dir.path(), &plan).expect("start_fresh");
        assert!(!outcome.is_success());
        assert_eq!(outcome.start_fresh_count(), 0);
        assert!(
            outcome
                .failures
                .iter()
                .any(|f| f.detail.contains("changed after the format scan"))
        );
        assert!(fixture::read_text(&session_path).contains(r#""tag": "b""#));
    }
}
