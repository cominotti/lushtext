// SPDX-License-Identifier: GPL-3.0-or-later

//! Rename-time migration of closed file-backed drafts in `manifest.json` and `.draft` bodies.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use lushtext_model::persistence::draft::{DraftEntry, DraftOrigin};
use lushtext_model::values::DraftId;

use super::{
    DraftSetAsideError, draft_body_path, draft_id_for_path, load_manifest_recovering,
    manifest_write_lock, save_manifest_locked, set_aside,
};
use crate::filesystem::{
    WriteLabel, metadata as fs_metadata, mutate as fs_mutate, write as fs_write,
};
use crate::persistence::recovery_metadata::RecoveryMetadataError;

/// Typed errors returned when migrating closed drafts across a path rename.
#[derive(Debug, thiserror::Error)]
pub enum DraftPathMigrationError {
    /// Failed to preserve a displaced destination draft in the set-aside store.
    #[error(
        "failed to preserve displaced draft {} before overwrite: {source}",
        draft_id
    )]
    PreserveDisplaced {
        /// Identifier of the displaced destination draft.
        draft_id: DraftId,
        /// Underlying set-aside error.
        #[source]
        source: DraftSetAsideError,
    },
    /// Failed to copy a draft body durably to its re-keyed `.draft` path.
    #[error("failed to copy draft body {} -> {}: {source}", from.display(), to.display())]
    CopyBody {
        /// Source `.draft` body path.
        from: PathBuf,
        /// Destination `.draft` body path.
        to: PathBuf,
        /// Underlying durable copy error.
        #[source]
        source: std::io::Error,
    },
    /// Failed to persist the updated `manifest.json`.
    #[error("failed to save updated draft manifest: {0}")]
    ManifestSave(#[from] RecoveryMetadataError),
    /// At least one draft entry or obsolete body failed during tree migration.
    #[error("{failed} draft(s) failed to migrate after moving {migrated}: {detail}")]
    Partial {
        /// Number of draft entries migrated cleanly.
        migrated: usize,
        /// Number of items that failed.
        failed: usize,
        /// First recorded failure summary.
        detail: String,
    },
}

fn rebase_path(candidate: &Path, old_path: &Path, new_path: &Path) -> Option<PathBuf> {
    if candidate == old_path {
        return Some(new_path.to_path_buf());
    }
    let rel = candidate.strip_prefix(old_path).ok()?;
    if rel.as_os_str().is_empty() {
        Some(new_path.to_path_buf())
    } else {
        Some(new_path.join(rel))
    }
}

struct MigratedItem {
    index: usize,
    old_id: DraftId,
    new_id: DraftId,
    new_original_path: PathBuf,
    old_body: PathBuf,
}

/// Migrate all persisted file-backed draft manifest entries and `.draft` bodies
/// under `old_path` to `new_path`.
///
/// Order of durability:
/// 1. Hold `manifest_write_lock` across load -> body copy -> manifest save.
/// 2. Preserve any existing displaced destination `.draft` via `set_aside::keep_copy`.
/// 3. Copy `old_id.draft` -> `new_id.draft` durably (keeping `TargetWriteGuard`).
/// 4. Persist updated `manifest.json`.
/// 5. Remove obsolete `old_id.draft` bodies only after `manifest.json` is durable.
///
/// # Errors
///
/// Returns an error when preserving a displaced draft, copying a body,
/// saving `manifest.json`, or deleting an obsolete body fails.
///
/// # Panics
///
/// Panics if the process-wide `manifest_write_lock` mutex is poisoned.
pub fn move_path_tree(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
) -> Result<usize, DraftPathMigrationError> {
    if old_path == new_path {
        return Ok(0);
    }

    let _lock = manifest_write_lock()
        .lock()
        .expect("draft manifest write lock poisoned");
    let load = load_manifest_recovering(data_dir);
    let mut manifest = load.value;

    let mut migrated_items = Vec::new();
    let mut failed = 0usize;
    let mut first_detail: Option<String> = None;

    for (index, entry) in manifest.drafts.iter().enumerate() {
        let DraftOrigin::FileBacked { original_path, .. } = &entry.origin else {
            continue;
        };
        let Some(new_original_path) = rebase_path(original_path, old_path, new_path) else {
            continue;
        };
        let old_id = entry.draft_id.clone();
        let new_id = draft_id_for_path(&new_original_path);
        let old_body = draft_body_path(data_dir, &old_id);
        let new_body = draft_body_path(data_dir, &new_id);

        if old_id != new_id
            && fs_metadata::exists(&old_body)
            && let Err(err) =
                prepare_target_and_copy(data_dir, &manifest.drafts, &old_body, &new_body, &new_id)
        {
            failed += 1;
            if first_detail.is_none() {
                first_detail = Some(err.to_string());
            }
            continue;
        }

        migrated_items.push(MigratedItem {
            index,
            old_id,
            new_id,
            new_original_path,
            old_body,
        });
    }

    if migrated_items.is_empty() && failed == 0 {
        return Ok(0);
    }

    if !migrated_items.is_empty() {
        let displaced_target_ids: HashSet<DraftId> = migrated_items
            .iter()
            .filter(|item| item.old_id != item.new_id)
            .map(|item| item.new_id.clone())
            .collect();

        for item in &migrated_items {
            if let Some(entry) = manifest.drafts.get_mut(item.index)
                && let DraftOrigin::FileBacked { original_path, .. } = &mut entry.origin
            {
                entry.draft_id = item.new_id.clone();
                *original_path = item.new_original_path.clone();
            }
        }

        let migrated_indices: HashSet<usize> = migrated_items.iter().map(|i| i.index).collect();
        let mut idx = 0usize;
        manifest.drafts.retain(|entry| {
            let keep =
                migrated_indices.contains(&idx) || !displaced_target_ids.contains(&entry.draft_id);
            idx += 1;
            keep
        });

        save_manifest_locked(data_dir, &manifest)?;

        let surviving_ids: HashSet<&DraftId> = manifest
            .drafts
            .iter()
            .map(|entry| &entry.draft_id)
            .collect();
        for item in &migrated_items {
            if item.old_id != item.new_id
                && !surviving_ids.contains(&item.old_id)
                && let Err(err) = fs_mutate::remove_file_if_exists(&item.old_body)
            {
                failed += 1;
                if first_detail.is_none() {
                    first_detail = Some(format!(
                        "failed to remove obsolete draft body {}: {err}",
                        item.old_body.display()
                    ));
                }
            }
        }
    }

    let migrated = migrated_items.len();
    if let Some(detail) = first_detail {
        return Err(DraftPathMigrationError::Partial {
            migrated,
            failed,
            detail,
        });
    }

    Ok(migrated)
}

fn prepare_target_and_copy(
    data_dir: &Path,
    existing_drafts: &[DraftEntry],
    old_body: &Path,
    new_body: &Path,
    new_id: &DraftId,
) -> Result<(), DraftPathMigrationError> {
    let _guard =
        crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(new_body)?;

    if fs_metadata::exists(new_body) {
        let displaced_secs = existing_drafts
            .iter()
            .find(|entry| &entry.draft_id == new_id)
            .map_or_else(
                || lushtext_model::values::UnixSecs::new(0),
                |entry| entry.saved_at_secs,
            );
        set_aside::keep_copy(data_dir, new_id, displaced_secs).map_err(|source| {
            DraftPathMigrationError::PreserveDisplaced {
                draft_id: new_id.clone(),
                source,
            }
        })?;
    }

    fs_write::copy_durable(old_body, new_body, WriteLabel::DRAFT).map_err(|source| {
        DraftPathMigrationError::CopyBody {
            from: old_body.to_path_buf(),
            to: new_body.to_path_buf(),
            source,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::{DirectoryScanPolicy, fixture as fs_fixture, metadata as fs_metadata};
    use crate::persistence::draft_service::{
        draft_body_path, draft_id_for_path, fixture as draft_fixture, load_manifest_recovering,
        read_draft, save_manifest, set_aside,
    };
    use lushtext_model::persistence::draft::{BackingFreshness, DraftEntry, DraftManifest};
    use lushtext_model::values::UnixSecs;

    #[test]
    fn move_path_tree_migrates_closed_file_and_directory_drafts_preserving_displaced() {
        let temp = tempfile::tempdir().expect("tempdir");
        let data_dir = temp.path().join("data");
        let workspace = temp.path().join("ws");
        let old_dir = workspace.join("dir_a");
        let new_dir = workspace.join("dir_b");
        fs_fixture::create_dir_all(&old_dir);
        fs_fixture::create_dir_all(&new_dir);

        let old_file = old_dir.join("note.txt");
        let new_file = new_dir.join("note.txt");
        fs_fixture::write_text(&new_file, "disk");

        let old_id = draft_id_for_path(&old_file);
        let new_id = draft_id_for_path(&new_file);
        draft_fixture::write_body(&data_dir, &old_id, "closed draft edits").expect("write old");
        draft_fixture::write_body(&data_dir, &new_id, "displaced destination draft")
            .expect("write new");

        save_manifest(
            &data_dir,
            &DraftManifest {
                drafts: vec![
                    DraftEntry::file_backed(
                        old_id.clone(),
                        &old_file,
                        BackingFreshness::UnknownAtSave,
                        UnixSecs::new(100),
                    ),
                    DraftEntry::file_backed(
                        new_id.clone(),
                        &new_file,
                        BackingFreshness::UnknownAtSave,
                        UnixSecs::new(50),
                    ),
                ],
                cleanup_continuation: None,
            },
        )
        .expect("save manifest");

        let migrated = move_path_tree(&data_dir, &old_dir, &new_dir).expect("move path tree");
        assert_eq!(migrated, 1);

        let manifest = load_manifest_recovering(&data_dir).value;
        assert_eq!(manifest.drafts.len(), 1);
        assert_eq!(manifest.drafts[0].draft_id, new_id);
        assert_eq!(manifest.drafts[0].original_path(), Some(new_file.as_path()));

        assert_eq!(
            read_draft(&data_dir, &new_id)
                .expect("read draft")
                .as_deref(),
            Some("closed draft edits")
        );
        assert!(!fs_metadata::exists(&draft_body_path(&data_dir, &old_id)));

        // Displaced body was preserved in set-aside before overwrite.
        let set_aside_scan = crate::filesystem::tree::scan_directory(
            &set_aside::dir(&data_dir),
            DirectoryScanPolicy::visible_workspace(),
        )
        .expect("scan set aside");
        assert_eq!(set_aside_scan.len(), 1);
    }
}
