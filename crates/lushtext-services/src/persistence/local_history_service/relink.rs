// SPDX-License-Identifier: GPL-3.0-or-later

//! Orphaned local-history lineage relink and deletion helpers.

use std::path::Path;

use lushtext_model::persistence::orphan_relink::policy::{
    RelinkKind, TargetSidecarOccupancy, relink_conflict_decision,
};
use lushtext_model::values::SidecarId;

use super::{
    DEFAULT_RETENTION_POLICY, LoadedHistoryDocument, LocalHistoryError, document_dir,
    lineage_index_file_name, load_history_index, local_history_dir, local_history_lock,
    migrate_loaded_document, note_storage, remove_obsolete_lineage, resolve_document_identity,
};

/// Delete an orphaned local-history lineage directory by `sidecar_id`.
pub(crate) fn delete_lineage_by_id(
    data_dir: &Path,
    sidecar_id: &SidecarId,
) -> Result<(), LocalHistoryError> {
    let _lock = local_history_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = local_history_dir(data_dir).join(sidecar_id.as_str());
    remove_obsolete_lineage(&dir)
}

/// Relink one orphaned local-history lineage to `new_path`, merging into any
/// existing destination lineage cleanly via [`migrate_loaded_document`].
pub(crate) fn relink_lineage_by_id(
    data_dir: &Path,
    source_sidecar_id: &SidecarId,
    new_path: &Path,
) -> Result<SidecarId, LocalHistoryError> {
    let _lock = local_history_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let doc_dir = local_history_dir(data_dir).join(source_sidecar_id.as_str());
    let index_path = doc_dir.join(lineage_index_file_name());
    let load = load_history_index(data_dir, &index_path);
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    let Some(document) = load.value else {
        return Err(LocalHistoryError::Inspect {
            path: index_path,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "orphaned local-history index missing",
            ),
        });
    };
    let new_identity = resolve_document_identity(new_path)?;
    let target_id = new_identity.sidecar_id.clone();
    let occupancy = if doc_dir == document_dir(data_dir, &new_identity) {
        TargetSidecarOccupancy::ResolvableOrSameLineage
    } else {
        TargetSidecarOccupancy::Absent
    };
    let _decision = relink_conflict_decision(RelinkKind::LocalHistory, occupancy);
    let mut loaded = LoadedHistoryDocument {
        dir: doc_dir,
        document,
    };
    migrate_loaded_document(
        data_dir,
        &mut loaded,
        new_identity,
        DEFAULT_RETENTION_POLICY.per_document_cap,
    )?;
    Ok(target_id)
}
