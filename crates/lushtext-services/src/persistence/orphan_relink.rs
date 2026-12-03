// SPDX-License-Identifier: GPL-3.0-or-later

//! Strictly CQS read/scan/relink/delete services for orphaned sidecars and local history.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lushtext_model::persistence::bookmark::BookmarkDocument;
use lushtext_model::persistence::document_note::DocumentNoteDocument;
use lushtext_model::persistence::folder_note::FolderNoteDocument;
use lushtext_model::persistence::local_history::LocalHistoryDocument;
use lushtext_model::persistence::orphan_relink::policy::{
    DualPathProbe, OrphanClassification, PathProbeState, SuggestionBudgetFacts,
    SuggestionLoopDisposition, classify_orphan_paths, suggestion_budget_disposition,
};
use lushtext_model::persistence::orphan_relink::{
    AdvisoryRelinkSuggestion, OrphanDetails, OrphanIdentity, OrphanScanReport, OrphanedSidecar,
    SuggestionConfidence,
};
use lushtext_model::persistence::sidecar_identity::Sha256Hasher;
use lushtext_model::values::{
    CharCount, ContentSha256, FileIdentity, SharedPath, SharedStr, SidecarId,
};
use thiserror::Error;

use crate::filesystem::types::{DirectoryScanPolicy, FileKind, PathStatus};
use crate::filesystem::{metadata as fs_metadata, tree as fs_tree};
use crate::notes::note_storage::{self, NoteRelinkOutcome};
use crate::notes::{bookmark_service, document_note_service, folder_note_service};
use crate::palette::FileIndex;
use crate::persistence::app_data_layout::lineage_index_file_name;
use crate::persistence::draft_service::{MAX_AUTOMATIC_DRAFT_BYTES, freshness};
use crate::persistence::local_history_service;
use crate::persistence::migration_ledger::migration_operation_lock;
use crate::persistence::recovery_metadata::RecoveryMetadataClass;

/// Bounded entry cap per sidecar folder during orphan discovery.
///
/// Kind: cap; power of two (`power-of-two-thresholds`).
pub const SIDECAR_SCAN_MAX_ENTRIES: usize = 4096;

/// Bounded local-history lineage directory cap during orphan discovery.
///
/// Kind: cap; power of two (`power-of-two-thresholds`).
pub const LOCAL_HISTORY_SCAN_MAX_LINEAGES: usize = 4096;

/// Failures returned while scanning, relinking, or deleting orphaned sidecars.
#[derive(Debug, Error)]
pub enum OrphanRelinkError {
    /// Failed to acquire the process-wide migration lock.
    #[error("migration-operation lock poisoned")]
    OperationLockPoisoned,
    /// Scanning an app-data sidecar directory failed.
    #[error("failed to scan sidecar directory {}: {source}", path.display())]
    ScanDirectory {
        /// Directory that failed to enumerate.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Selected relink destination does not exist or cannot be resolved cleanly.
    #[error("selected relink target does not exist or has wrong type: {}", path.display())]
    InvalidTarget {
        /// User-selected destination path.
        path: PathBuf,
    },
    /// Local-history relink or delete failure.
    #[error(transparent)]
    LocalHistory(#[from] crate::persistence::local_history_service::LocalHistoryError),
    /// Bookmark relink or delete failure.
    #[error(transparent)]
    Bookmark(#[from] bookmark_service::BookmarkServiceError),
    /// Document-note relink or delete failure.
    #[error(transparent)]
    DocumentNote(#[from] document_note_service::DocumentNoteError),
    /// Folder-note relink or delete failure.
    #[error(transparent)]
    FolderNote(#[from] folder_note_service::FolderNoteError),
}

/// Request to explicitly relink one orphaned sidecar to a user-confirmed path.
#[derive(Debug, Clone, Copy)]
pub struct RelinkOrphanRequest<'a> {
    /// Application data root holding persisted sidecars.
    pub data_dir: &'a Path,
    /// Orphaned sidecar chosen by the user.
    pub orphan: &'a OrphanedSidecar,
    /// User-confirmed destination file or directory path on disk.
    pub new_target_path: &'a Path,
}

/// Result of executing [`relink_orphaned_sidecar`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelinkOrphanOutcome {
    /// Orphaned data was migrated to `destination` under `sidecar_id`.
    Relinked {
        /// Canonical sidecar ID at `destination`.
        sidecar_id: SidecarId,
        /// Destination path confirmed by the user.
        destination: SharedPath,
    },
    /// Destination already contained conflicting user-authored note content;
    /// both existing destination note and orphaned sidecar remain intact.
    ConflictPreserved {
        /// Human-readable reason explaining why nothing was overwritten.
        reason: SharedStr,
    },
}

/// Request to delete one orphaned sidecar permanently after user confirmation.
#[derive(Debug, Clone, Copy)]
pub struct DeleteOrphanRequest<'a> {
    /// Application data root holding persisted sidecars.
    pub data_dir: &'a Path,
    /// Orphaned sidecar to remove from disk.
    pub orphan: &'a OrphanedSidecar,
}

/// Read-only query discovering orphaned local-history, bookmark, document-note,
/// and folder-note sidecars under `data_dir`.
///
/// Never mutates or quarantines sidecars, and classifies an item as orphaned
/// **only** when both recorded `display_path` and `canonical_path` report
/// [`PathStatus::Missing`]. Unreadable or unmounted errors never classify as
/// orphaned.
///
/// # Errors
///
/// Returns [`OrphanRelinkError::ScanDirectory`] if an existing sidecar root
/// cannot be enumerated.
pub fn scan_orphaned_sidecars(data_dir: &Path) -> Result<OrphanScanReport, OrphanRelinkError> {
    let mut report = OrphanScanReport::default();

    scan_json_sidecars::<BookmarkDocument, _>(
        &bookmark_service::bookmarks_dir(data_dir),
        RecoveryMetadataClass::BookmarkSidecar,
        &mut report,
        |doc| {
            if doc.bookmarks.is_empty() {
                return None;
            }
            let updated_at = doc.bookmarks.iter().map(|b| b.updated_at_secs).max();
            Some(OrphanedSidecar {
                identity: OrphanIdentity::Document(doc.identity),
                details: OrphanDetails::Bookmark {
                    count: doc.bookmarks.len(),
                },
                updated_at,
            })
        },
    )?;

    scan_json_sidecars::<DocumentNoteDocument, _>(
        &document_note_service::document_notes_dir(data_dir),
        RecoveryMetadataClass::DocumentNoteSidecar,
        &mut report,
        |doc| {
            if doc.note.is_empty() {
                return None;
            }
            let updated_at = Some(doc.note.updated_at_secs);
            let char_count = CharCount::from_usize_saturating(doc.note.text.chars().count());
            let title_preview = SharedStr::from(doc.note.preview_line());
            Some(OrphanedSidecar {
                identity: OrphanIdentity::Document(doc.identity),
                details: OrphanDetails::DocumentNote {
                    title_preview,
                    char_count,
                },
                updated_at,
            })
        },
    )?;

    let mut seen_folder_ids = HashSet::new();
    let build_folder_orphan = |doc: FolderNoteDocument| {
        if doc.note.is_empty() {
            return None;
        }
        let updated_at = Some(doc.note.updated_at_secs);
        let char_count = CharCount::from_usize_saturating(doc.note.text.chars().count());
        let title_preview = SharedStr::from(doc.note.preview_line());
        Some(OrphanedSidecar {
            identity: OrphanIdentity::Folder(doc.identity),
            details: OrphanDetails::FolderNote {
                title_preview,
                char_count,
            },
            updated_at,
        })
    };

    scan_json_sidecars::<FolderNoteDocument, _>(
        &folder_note_service::folder_notes_dir(data_dir),
        RecoveryMetadataClass::FolderNoteSidecar,
        &mut report,
        |doc| {
            let orphan = build_folder_orphan(doc)?;
            seen_folder_ids.insert(orphan.identity.sidecar_id().clone());
            Some(orphan)
        },
    )?;

    scan_json_sidecars::<FolderNoteDocument, _>(
        &folder_note_service::legacy_folder_notes_dir(data_dir),
        RecoveryMetadataClass::FolderNoteSidecar,
        &mut report,
        |doc| {
            if seen_folder_ids.contains(&doc.identity.sidecar_id) {
                return None;
            }
            build_folder_orphan(doc)
        },
    )?;

    scan_local_history_orphans(data_dir, &mut report)?;

    report.items.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| {
                left.identity
                    .display_path()
                    .cmp(right.identity.display_path())
            })
            .then_with(|| {
                (left.details.relink_kind() as u8).cmp(&(right.details.relink_kind() as u8))
            })
    });

    Ok(report)
}

/// Read-only bounded advisory candidate matching across open workspace folders.
///
/// Stops as soon as `max_candidates` paths have been examined or `max_millis`
/// elapsed. Never mutates disk or auto-relinks any sidecar.
#[must_use]
pub fn find_advisory_suggestions(
    orphan: &OrphanedSidecar,
    search_roots: &[PathBuf],
    file_index: Option<&FileIndex>,
    max_candidates: usize,
    max_duration: Duration,
) -> Vec<AdvisoryRelinkSuggestion> {
    if orphan.identity.is_folder() || max_candidates == 0 || max_duration.is_zero() {
        return Vec::new();
    }
    let expected_file_id = orphan.identity.last_file_identity();
    let expected_sha256 = match orphan.details {
        OrphanDetails::LocalHistory {
            latest_content_sha256,
            ..
        } => latest_content_sha256,
        _ => None,
    };
    if expected_file_id.is_none() && expected_sha256.is_none() {
        return Vec::new();
    }

    let started = Instant::now();
    let mut state = CandidateMatchState::new(
        expected_file_id,
        expected_sha256,
        started,
        max_candidates,
        max_duration,
    );

    if let Some(index) = file_index {
        for file in index.files() {
            let path = file.path();
            if !state.inspect_candidate(&path) {
                break;
            }
        }
    } else {
        for root in search_roots {
            if !state.can_continue() {
                break;
            }
            walk_candidates_bounded(root, &mut state);
        }
    }

    state.finish()
}

/// Command: explicitly relink an orphaned sidecar to a verified target path
/// under the global migration lock and target write guards.
///
/// # Errors
///
/// Returns [`OrphanRelinkError`] when the lock is poisoned, the target path is
/// missing or has the wrong entry kind, or persistence fails.
pub fn relink_orphaned_sidecar(
    request: RelinkOrphanRequest<'_>,
) -> Result<RelinkOrphanOutcome, OrphanRelinkError> {
    let expected_folder = request.orphan.identity.is_folder();
    match fs_metadata::path_status(request.new_target_path) {
        Ok(PathStatus::Directory) if expected_folder => {}
        Ok(PathStatus::File) if !expected_folder => {}
        _ => {
            return Err(OrphanRelinkError::InvalidTarget {
                path: request.new_target_path.to_path_buf(),
            });
        }
    }

    let _operation_guard = migration_operation_lock()
        .lock()
        .map_err(|_| OrphanRelinkError::OperationLockPoisoned)?;
    let source_id = request.orphan.identity.sidecar_id();
    let destination = SharedPath::from(request.new_target_path);

    match &request.orphan.details {
        OrphanDetails::LocalHistory { .. } => {
            let sidecar_id = local_history_service::relink_lineage_by_id(
                request.data_dir,
                source_id,
                request.new_target_path,
            )?;
            Ok(RelinkOrphanOutcome::Relinked {
                sidecar_id,
                destination,
            })
        }
        OrphanDetails::Bookmark { .. } => {
            let sidecar_id = bookmark_service::relink_sidecar_by_id(
                request.data_dir,
                source_id,
                request.new_target_path,
            )?;
            Ok(RelinkOrphanOutcome::Relinked {
                sidecar_id,
                destination,
            })
        }
        OrphanDetails::DocumentNote { .. } => {
            match document_note_service::relink_sidecar_by_id(
                request.data_dir,
                source_id,
                request.new_target_path,
            )? {
                NoteRelinkOutcome::Relinked(sidecar_id) => Ok(RelinkOrphanOutcome::Relinked {
                    sidecar_id,
                    destination,
                }),
                NoteRelinkOutcome::ConflictPreserved => {
                    Ok(RelinkOrphanOutcome::ConflictPreserved {
                        reason: SharedStr::from(
                            "Destination already has another document note; both notes were preserved.",
                        ),
                    })
                }
            }
        }
        OrphanDetails::FolderNote { .. } => {
            match folder_note_service::relink_sidecar_by_id(
                request.data_dir,
                source_id,
                request.new_target_path,
            )? {
                NoteRelinkOutcome::Relinked(sidecar_id) => Ok(RelinkOrphanOutcome::Relinked {
                    sidecar_id,
                    destination,
                }),
                NoteRelinkOutcome::ConflictPreserved => {
                    Ok(RelinkOrphanOutcome::ConflictPreserved {
                        reason: SharedStr::from(
                            "Destination already has another folder note; both notes were preserved.",
                        ),
                    })
                }
            }
        }
    }
}

/// Command: permanently remove one orphaned sidecar or local-history lineage.
///
/// # Errors
///
/// Returns [`OrphanRelinkError`] if locking or deleting the sidecar fails.
pub fn delete_orphaned_sidecar(request: DeleteOrphanRequest<'_>) -> Result<(), OrphanRelinkError> {
    let _operation_guard = migration_operation_lock()
        .lock()
        .map_err(|_| OrphanRelinkError::OperationLockPoisoned)?;
    let sidecar_id = request.orphan.identity.sidecar_id();
    match &request.orphan.details {
        OrphanDetails::LocalHistory { .. } => {
            local_history_service::delete_lineage_by_id(request.data_dir, sidecar_id)?;
        }
        OrphanDetails::Bookmark { .. } => {
            bookmark_service::delete_sidecar_by_id(request.data_dir, sidecar_id)?;
        }
        OrphanDetails::DocumentNote { .. } => {
            document_note_service::delete_sidecar_by_id(request.data_dir, sidecar_id)?;
        }
        OrphanDetails::FolderNote { .. } => {
            folder_note_service::delete_sidecar_by_id(request.data_dir, sidecar_id)?;
        }
    }
    Ok(())
}

fn scan_json_sidecars<T, F>(
    dir: &Path,
    metadata_class: RecoveryMetadataClass,
    report: &mut OrphanScanReport,
    mut build: F,
) -> Result<(), OrphanRelinkError>
where
    T: serde::de::DeserializeOwned,
    F: FnMut(T) -> Option<OrphanedSidecar>,
{
    match fs_metadata::path_status(dir) {
        Ok(PathStatus::Missing) => return Ok(()),
        Ok(PathStatus::Directory) => {}
        Ok(_) => {
            report.skipped_entries += 1;
            return Ok(());
        }
        Err(source) => {
            return Err(OrphanRelinkError::ScanDirectory {
                path: dir.to_path_buf(),
                source,
            });
        }
    }

    let policy = DirectoryScanPolicy {
        max_entries: SIDECAR_SCAN_MAX_ENTRIES,
        include_hidden: true,
    };
    let mut visited = 0usize;
    fs_tree::visit_directory(dir, policy, |entry| {
        visited += 1;
        if entry.kind != FileKind::File
            || entry.path.extension().and_then(std::ffi::OsStr::to_str) != Some("json")
        {
            return ControlFlow::Continue(());
        }
        let Some(doc) = note_storage::peek_json_file::<T>(&entry.path, metadata_class) else {
            report.skipped_entries += 1;
            return ControlFlow::Continue(());
        };
        if let Some(orphan) = build(doc)
            && classify_paths_as_orphan(&orphan.identity) == OrphanClassification::Orphaned
        {
            report.items.push(orphan);
        }
        ControlFlow::Continue(())
    })
    .map_err(|source| OrphanRelinkError::ScanDirectory {
        path: dir.to_path_buf(),
        source,
    })?;
    if visited >= policy.max_entries {
        report.skipped_entries += 1;
    }
    Ok(())
}

fn scan_local_history_orphans(
    data_dir: &Path,
    report: &mut OrphanScanReport,
) -> Result<(), OrphanRelinkError> {
    let dir = local_history_service::local_history_dir(data_dir);
    match fs_metadata::path_status(&dir) {
        Ok(PathStatus::Missing) => return Ok(()),
        Ok(PathStatus::Directory) => {}
        Ok(_) => {
            report.skipped_entries += 1;
            return Ok(());
        }
        Err(source) => return Err(OrphanRelinkError::ScanDirectory { path: dir, source }),
    }

    let policy = DirectoryScanPolicy {
        max_entries: LOCAL_HISTORY_SCAN_MAX_LINEAGES,
        include_hidden: true,
    };
    let mut visited = 0usize;
    fs_tree::visit_directory(&dir, policy, |entry| {
        visited += 1;
        if entry.kind != FileKind::Directory {
            return ControlFlow::Continue(());
        }
        let index_path = entry.path.join(lineage_index_file_name());
        let Some(doc) = note_storage::peek_json_file::<LocalHistoryDocument>(
            &index_path,
            RecoveryMetadataClass::LocalHistoryIndex,
        ) else {
            report.skipped_entries += 1;
            return ControlFlow::Continue(());
        };
        if doc.snapshots.is_empty() {
            return ControlFlow::Continue(());
        }
        let latest_content_sha256 = doc.snapshots.first().map(|s| s.content_sha256);
        let updated_at = doc
            .snapshots
            .first()
            .map(|s| s.captured_at_millis.to_unix_secs_floor());
        let orphan = OrphanedSidecar {
            identity: OrphanIdentity::Document(doc.identity),
            details: OrphanDetails::LocalHistory {
                snapshot_count: doc.snapshots.len(),
                latest_content_sha256,
            },
            updated_at,
        };
        if classify_paths_as_orphan(&orphan.identity) == OrphanClassification::Orphaned {
            report.items.push(orphan);
        }
        ControlFlow::Continue(())
    })
    .map_err(|source| OrphanRelinkError::ScanDirectory { path: dir, source })?;
    if visited >= policy.max_entries {
        report.skipped_entries += 1;
    }
    Ok(())
}

fn classify_paths_as_orphan(identity: &OrphanIdentity) -> OrphanClassification {
    classify_orphan_paths(DualPathProbe {
        display: probe_path_state(identity.display_path()),
        canonical: probe_path_state(identity.canonical_path()),
    })
}

fn probe_path_state(path: &Path) -> PathProbeState {
    match fs_metadata::path_status(path) {
        Ok(PathStatus::Missing) => PathProbeState::Missing,
        Ok(PathStatus::File | PathStatus::Directory | PathStatus::Other) => PathProbeState::Present,
        Err(_) => PathProbeState::InaccessibleOrError,
    }
}

struct CandidateMatchState {
    expected_file_id: Option<FileIdentity>,
    expected_sha256: Option<ContentSha256>,
    started: Instant,
    max_candidates: usize,
    max_duration: Duration,
    scanned: usize,
    seen_paths: HashSet<PathBuf>,
    suggestions: Vec<AdvisoryRelinkSuggestion>,
}

impl CandidateMatchState {
    fn new(
        expected_file_id: Option<FileIdentity>,
        expected_sha256: Option<ContentSha256>,
        started: Instant,
        max_candidates: usize,
        max_duration: Duration,
    ) -> Self {
        Self {
            expected_file_id,
            expected_sha256,
            started,
            max_candidates,
            max_duration,
            scanned: 0,
            seen_paths: HashSet::new(),
            suggestions: Vec::new(),
        }
    }

    fn can_continue(&self) -> bool {
        matches!(
            suggestion_budget_disposition(SuggestionBudgetFacts {
                scanned_candidates: self.scanned,
                elapsed: self.started.elapsed(),
                max_candidates: self.max_candidates,
                max_duration: self.max_duration,
            }),
            SuggestionLoopDisposition::Continue
        )
    }

    fn inspect_candidate(&mut self, path: &Path) -> bool {
        if !self.can_continue() {
            return false;
        }
        if !self.seen_paths.insert(path.to_path_buf()) {
            return true;
        }
        self.scanned += 1;

        if let Some(expected_id) = self.expected_file_id
            && fs_metadata::link_identity(path).ok().flatten() == Some(expected_id)
        {
            self.suggestions.push(AdvisoryRelinkSuggestion {
                candidate_path: SharedPath::from(path),
                confidence: SuggestionConfidence::FileIdentityMatch,
            });
            return self.can_continue();
        }

        if let Some(expected_sha) = self.expected_sha256
            && let Ok(facts) = fs_metadata::file_stat(path)
            && facts.kind == FileKind::File
            && facts.byte_size <= MAX_AUTOMATIC_DRAFT_BYTES
        {
            let matched = if facts.byte_size == 0 {
                Sha256Hasher::new().finalize() == expected_sha
            } else {
                let started = self.started;
                let max_duration = self.max_duration;
                freshness::bounded_file_sha256_until(path, || started.elapsed() >= max_duration)
                    .ok()
                    == Some(expected_sha)
            };
            if matched {
                self.suggestions.push(AdvisoryRelinkSuggestion {
                    candidate_path: SharedPath::from(path),
                    confidence: SuggestionConfidence::ContentHashMatch,
                });
            }
        }

        self.can_continue()
    }

    fn finish(mut self) -> Vec<AdvisoryRelinkSuggestion> {
        self.suggestions.sort_by(|left, right| {
            confidence_rank(left.confidence)
                .cmp(&confidence_rank(right.confidence))
                .then_with(|| left.candidate_path.cmp(&right.candidate_path))
        });
        self.suggestions
    }
}

const fn confidence_rank(confidence: SuggestionConfidence) -> u8 {
    match confidence {
        SuggestionConfidence::FileIdentityMatch => 0,
        SuggestionConfidence::ContentHashMatch => 1,
    }
}

fn walk_candidates_bounded(root: &Path, state: &mut CandidateMatchState) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if !state.can_continue() {
            break;
        }
        let policy = DirectoryScanPolicy {
            max_entries: state.max_candidates,
            include_hidden: false,
        };
        let _ = fs_tree::visit_directory(&dir, policy, |entry| {
            if !state.can_continue() {
                return ControlFlow::Break(());
            }
            if entry.is_symlink {
                return ControlFlow::Continue(());
            }
            match entry.kind {
                FileKind::File => {
                    if !state.inspect_candidate(&entry.path) {
                        return ControlFlow::Break(());
                    }
                }
                FileKind::Directory => stack.push(entry.path),
                FileKind::Other => {}
            }
            ControlFlow::Continue(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;
    use lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin;
    use lushtext_services_test_support::assert_no_mutation_on_suggestions;
    use tempfile::TempDir;

    mod lushtext_services_test_support {
        use super::*;
        pub(super) fn assert_no_mutation_on_suggestions(
            data_dir: &Path,
            target: &Path,
            orphan: &OrphanedSidecar,
            root: &Path,
        ) {
            let suggestions = find_advisory_suggestions(
                orphan,
                &[root.to_path_buf()],
                None,
                512,
                Duration::from_millis(50),
            );
            assert!(
                suggestions
                    .iter()
                    .any(|s| s.candidate_path.as_path() == target)
            );
            assert!(
                local_history_service::list_snapshots_for_path(data_dir, target)
                    .expect("list snapshots")
                    .is_empty()
            );
        }
    }

    #[test]
    fn advisory_scan_respects_candidate_cap_and_never_mutates() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        fixture::create_dir_all(&data_dir);
        let ws = dir.path().join("ws");
        fixture::create_dir_all(&ws);

        let old_file = ws.join("deleted.txt");
        fixture::write_text(&old_file, "unique match payload\n");
        local_history_service::capture_snapshot_for_path(
            &data_dir,
            &old_file,
            "unique match payload\n",
            LocalHistorySnapshotOrigin::Save,
            local_history_service::LocalHistoryCapturePolicy::PreserveDuplicate,
        )
        .expect("capture");
        fixture::remove_file(&old_file);

        let report = scan_orphaned_sidecars(&data_dir).expect("scan");
        assert_eq!(report.items.len(), 1);
        let orphan = &report.items[0];

        let target = ws.join("relocated.txt");
        fixture::write_text(&target, "unique match payload\n");
        assert_no_mutation_on_suggestions(&data_dir, &target, orphan, &ws);

        // Verify candidate cap stops cleanly when max_candidates is tiny.
        let extra = ws.join("other-a.txt");
        fixture::write_text(&extra, "other\n");
        let capped = find_advisory_suggestions(orphan, &[ws], None, 0, Duration::from_millis(50));
        assert!(capped.is_empty());
    }

    #[test]
    fn unreadable_or_blocked_paths_never_classify_as_orphaned() {
        // Pure policy invariant covers InaccessibleOrError unconditionally.
        assert_eq!(
            classify_orphan_paths(DualPathProbe {
                display: PathProbeState::InaccessibleOrError,
                canonical: PathProbeState::Missing,
            }),
            OrphanClassification::ActiveOrAccessible
        );
        assert_eq!(
            classify_orphan_paths(DualPathProbe {
                display: PathProbeState::Missing,
                canonical: PathProbeState::InaccessibleOrError,
            }),
            OrphanClassification::ActiveOrAccessible
        );

        // Non-file obstruction (e.g. a file path replaced by a directory) blocks orphaning cleanly without chmod/root assumptions.
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        fixture::create_dir_all(&data_dir);
        let obstructed = dir.path().join("obstructed.txt");
        fixture::write_text(&obstructed, "secret body\n");
        let note = lushtext_model::persistence::note::RichNoteBody::new("Do not orphan me\n");
        document_note_service::save_for_path(&data_dir, &obstructed, &note).expect("save doc note");
        fixture::remove_file(&obstructed);
        fixture::create_dir_all(&obstructed);

        let report = scan_orphaned_sidecars(&data_dir).expect("scan");
        assert!(
            report.items.is_empty(),
            "obstructed non-missing sidecar target must never be flagged orphaned"
        );
    }

    #[test]
    fn legacy_folder_note_is_discovered_and_preserved_against_conflict() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        fixture::create_dir_all(&data_dir);

        let missing_folder = dir.path().join("deleted-folder");
        fixture::create_dir_all(&missing_folder);
        let orphan_identity =
            folder_note_service::resolve_folder_note_identity(&missing_folder).expect("identity");
        let legacy_dir = folder_note_service::legacy_folder_notes_dir(&data_dir);
        fixture::create_dir_all(&legacy_dir);
        let orphan_doc = FolderNoteDocument {
            identity: orphan_identity.clone(),
            note: lushtext_model::persistence::note::RichNoteBody::new("Legacy orphan note\n"),
        };
        crate::persistence::recovery_metadata::save_enveloped_json_path_as::<FolderNoteDocument, _>(
            &crate::persistence::recovery_metadata::RecoveryLoadConfig::new(
                &data_dir,
                &legacy_dir.join(note_storage::sidecar_filename(&orphan_identity.sidecar_id)),
                RecoveryMetadataClass::FolderNoteSidecar,
            ),
            folder_note_service::legacy_folder_note_envelope_kind(),
            &orphan_doc,
        )
        .expect("save legacy orphan");
        fixture::remove_dir_all(&missing_folder);

        let dest_folder = dir.path().join("existing-folder");
        fixture::create_dir_all(&dest_folder);
        let dest_identity =
            folder_note_service::resolve_folder_note_identity(&dest_folder).expect("dest id");
        let dest_doc = FolderNoteDocument {
            identity: dest_identity.clone(),
            note: lushtext_model::persistence::note::RichNoteBody::new("Existing legacy note\n"),
        };
        crate::persistence::recovery_metadata::save_enveloped_json_path_as::<FolderNoteDocument, _>(
            &crate::persistence::recovery_metadata::RecoveryLoadConfig::new(
                &data_dir,
                &legacy_dir.join(note_storage::sidecar_filename(&dest_identity.sidecar_id)),
                RecoveryMetadataClass::FolderNoteSidecar,
            ),
            folder_note_service::legacy_folder_note_envelope_kind(),
            &dest_doc,
        )
        .expect("save dest legacy note");

        let report = scan_orphaned_sidecars(&data_dir).expect("scan legacy orphan");
        assert_eq!(report.items.len(), 1);
        assert_eq!(
            report.items[0].identity.sidecar_id(),
            &orphan_identity.sidecar_id
        );

        let outcome = relink_orphaned_sidecar(RelinkOrphanRequest {
            data_dir: &data_dir,
            orphan: &report.items[0],
            new_target_path: &dest_folder,
        })
        .expect("relink conflict preserved");
        assert!(matches!(
            outcome,
            RelinkOrphanOutcome::ConflictPreserved { .. }
        ));
        assert_eq!(
            folder_note_service::load_for_folder(&data_dir, &dest_folder)
                .expect("load dest")
                .expect("dest present")
                .note
                .text,
            "Existing legacy note"
        );
    }

    #[test]
    fn corrupt_sidecar_increments_skipped_entries_within_scan_bounds() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        let bookmarks = bookmark_service::bookmarks_dir(&data_dir);
        fixture::create_dir_all(&bookmarks);
        fixture::write_text(&bookmarks.join("corrupt.json"), "{broken json");

        let report = scan_orphaned_sidecars(&data_dir).expect("scan with corrupt entry");
        assert_eq!(report.skipped_entries, 1);
    }
}
