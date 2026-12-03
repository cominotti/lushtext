// SPDX-License-Identifier: GPL-3.0-or-later

use crate::common::TestContext;
use lushtext_model::persistence::bookmark::BookmarkRecord;
use lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin;
use lushtext_model::persistence::note::RichNoteBody;
use lushtext_model::persistence::orphan_relink::{
    ORPHAN_SUGGESTION_MAX_CANDIDATES, ORPHAN_SUGGESTION_MAX_MILLIS, OrphanDetails, OrphanScanReport,
};
use lushtext_model::values::{LineIndex, UnixSecs};
use lushtext_services::filesystem::{fixture, metadata as fs_metadata};
use lushtext_services::notes::{bookmark_service, document_note_service, folder_note_service};
use lushtext_services::persistence::local_history_service::{self, LocalHistoryCapturePolicy};
use lushtext_services::persistence::migration_ledger::{
    self, MoveTargetKind, TrackedMoveRequest, execute_tracked_move,
};
use lushtext_services::persistence::orphan_relink::{
    DeleteOrphanRequest, RelinkOrphanOutcome, RelinkOrphanRequest, delete_orphaned_sidecar,
    find_advisory_suggestions, relink_orphaned_sidecar, scan_orphaned_sidecars,
};
use lushtext_services::persistence::recent_documents;

#[test]
fn tracked_move_file_across_folders_migrates_sidecars_history_and_recents() {
    let ctx = TestContext::new();
    let src_dir = ctx.mkdir("ws/src");
    let dst_dir = ctx.mkdir("ws/dst");
    let old_file = ctx.write_file("ws/src/guide.md", "# Guide\nbody\n");
    let new_file = dst_dir.join("guide.md");
    assert!(src_dir.is_dir());

    bookmark_service::save_for_path(
        ctx.data_dir(),
        &old_file,
        &[BookmarkRecord::new(
            LineIndex::new(0),
            Some("Important section".to_string()),
        )],
    )
    .expect("save bookmarks");
    document_note_service::save_for_path(
        ctx.data_dir(),
        &old_file,
        &RichNoteBody::new("Notes for guide\n"),
    )
    .expect("save document note");
    local_history_service::capture_snapshot_for_path(
        ctx.data_dir(),
        &old_file,
        "# Guide\nbody\n",
        LocalHistorySnapshotOrigin::Save,
        LocalHistoryCapturePolicy::PreserveDuplicate,
    )
    .expect("save local history");
    let old_bookmark_id = bookmark_service::resolve_document_identity(&old_file)
        .expect("old bookmark identity")
        .sidecar_id;
    let old_history_id = local_history_service::resolve_document_identity(&old_file)
        .expect("old history identity")
        .sidecar_id;
    let mut recents = recent_documents::load(ctx.data_dir()).entries;
    recent_documents::add_or_update(&mut recents, old_file.clone(), None, UnixSecs::new(100));
    recent_documents::save(ctx.data_dir(), &recents).expect("save recents");

    let outcome = execute_tracked_move(TrackedMoveRequest::new(
        ctx.data_dir(),
        &old_file,
        &new_file,
        MoveTargetKind::File,
    ))
    .expect("tracked move should succeed");
    assert!(outcome.kind_failures.is_empty());
    assert!(!fs_metadata::exists(&old_file));
    assert!(fs_metadata::exists(&new_file));

    assert_eq!(
        bookmark_service::load_for_path(ctx.data_dir(), &new_file)
            .expect("load migrated bookmarks")
            .bookmarks
            .len(),
        1
    );
    assert!(!fs_metadata::exists(
        &bookmark_service::bookmarks_dir(ctx.data_dir())
            .join(format!("{}.json", old_bookmark_id.as_str()))
    ));
    assert_eq!(
        document_note_service::load_for_path(ctx.data_dir(), &new_file)
            .expect("load migrated doc note")
            .map(|doc| doc.note.text)
            .as_deref(),
        Some("Notes for guide")
    );
    assert!(!fs_metadata::exists(
        &document_note_service::document_notes_dir(ctx.data_dir())
            .join(format!("{}.json", old_bookmark_id.as_str()))
    ));
    assert_eq!(
        local_history_service::list_snapshots_for_path(ctx.data_dir(), &new_file)
            .expect("list migrated history")
            .len(),
        1
    );
    assert!(!fs_metadata::exists(
        &local_history_service::local_history_dir(ctx.data_dir()).join(old_history_id.as_str())
    ));
    let updated_recents = recent_documents::load(ctx.data_dir()).entries;
    assert!(updated_recents.iter().any(|entry| entry.path == new_file));
    assert!(!updated_recents.iter().any(|entry| entry.path == old_file));
    assert!(
        migration_ledger::load_recovering(ctx.data_dir())
            .value
            .entries
            .is_empty()
    );
}

#[test]
fn tracked_move_directory_migrates_folder_note_and_nested_file_sidecars() {
    let ctx = TestContext::new();
    let old_dir = ctx.mkdir("ws/alpha/sub");
    let dst_parent = ctx.mkdir("ws/beta");
    let nested_old = ctx.write_file("ws/alpha/sub/notes.txt", "alpha body\n");
    let new_dir = dst_parent.join("sub");
    let nested_new = new_dir.join("notes.txt");

    folder_note_service::save_for_folder(
        ctx.data_dir(),
        &old_dir,
        &RichNoteBody::new("Folder note body\n"),
    )
    .expect("save folder note");
    document_note_service::save_for_path(
        ctx.data_dir(),
        &nested_old,
        &RichNoteBody::new("Nested note\n"),
    )
    .expect("save nested doc note");
    local_history_service::capture_snapshot_for_path(
        ctx.data_dir(),
        &nested_old,
        "alpha body\n",
        LocalHistorySnapshotOrigin::Save,
        LocalHistoryCapturePolicy::PreserveDuplicate,
    )
    .expect("save nested history");

    execute_tracked_move(TrackedMoveRequest::new(
        ctx.data_dir(),
        &old_dir,
        &new_dir,
        MoveTargetKind::Directory,
    ))
    .expect("directory move should succeed");

    assert!(!fs_metadata::exists(&old_dir));
    assert!(fs_metadata::exists(&nested_new));
    assert_eq!(
        folder_note_service::load_for_folder(ctx.data_dir(), &new_dir)
            .expect("load moved folder note")
            .map(|doc| doc.note.text)
            .as_deref(),
        Some("Folder note body")
    );
    assert_eq!(
        document_note_service::load_for_path(ctx.data_dir(), &nested_new)
            .expect("load moved nested doc note")
            .map(|doc| doc.note.text)
            .as_deref(),
        Some("Nested note")
    );
    assert_eq!(
        local_history_service::list_snapshots_for_path(ctx.data_dir(), &nested_new)
            .expect("load moved nested history")
            .len(),
        1
    );
}

#[test]
fn orphan_scan_requires_both_paths_missing_and_skips_live_or_unreadable_targets() {
    let ctx = TestContext::new();
    let live_file = ctx.write_file("ws/live.txt", "still here\n");
    let missing_file = ctx.write_file("ws/gone.txt", "externally moved body\n");
    let missing_folder = ctx.mkdir("ws/old-folder");

    document_note_service::save_for_path(
        ctx.data_dir(),
        &live_file,
        &RichNoteBody::new("Live note\n"),
    )
    .expect("live doc note");
    document_note_service::save_for_path(
        ctx.data_dir(),
        &missing_file,
        &RichNoteBody::new("Orphan doc note\n"),
    )
    .expect("missing doc note");
    bookmark_service::save_for_path(
        ctx.data_dir(),
        &missing_file,
        &[BookmarkRecord::new(
            LineIndex::new(0),
            Some("line".to_string()),
        )],
    )
    .expect("missing bookmark");
    local_history_service::capture_snapshot_for_path(
        ctx.data_dir(),
        &missing_file,
        "externally moved body\n",
        LocalHistorySnapshotOrigin::Save,
        LocalHistoryCapturePolicy::PreserveDuplicate,
    )
    .expect("missing history");
    folder_note_service::save_for_folder(
        ctx.data_dir(),
        &missing_folder,
        &RichNoteBody::new("Orphan folder note\n"),
    )
    .expect("missing folder note");

    // Simulate external move/delete outside LushText.
    fixture::remove_file(&missing_file);
    fixture::remove_dir_all(&missing_folder);

    let report: OrphanScanReport =
        scan_orphaned_sidecars(ctx.data_dir()).expect("scan orphaned sidecars");
    assert_eq!(report.items.len(), 4);
    assert!(
        report
            .items
            .iter()
            .all(|item| item.identity.display_path() != live_file.as_path()),
        "live path must never be reported as orphaned"
    );

    // Move gone.txt body to an externally relocated file and verify bounded advisory match.
    let relocated = ctx.write_file("ws/relocated/gone-renamed.txt", "externally moved body\n");
    let history_orphan = report
        .items
        .iter()
        .find(|item| matches!(item.details, OrphanDetails::LocalHistory { .. }))
        .expect("local history orphan present");
    let suggestions = find_advisory_suggestions(
        history_orphan,
        &[ctx.path().join("ws")],
        None,
        ORPHAN_SUGGESTION_MAX_CANDIDATES,
        std::time::Duration::from_millis(ORPHAN_SUGGESTION_MAX_MILLIS),
    );
    assert!(
        suggestions
            .iter()
            .any(|s| s.candidate_path.as_path() == relocated.as_path()),
        "advisory scan should discover matching relocated file by identity or hash"
    );
    // Advisory suggestions never mutate sidecars on disk.
    assert_eq!(
        local_history_service::list_snapshots_for_path(ctx.data_dir(), &relocated)
            .expect("list snapshots at relocated before relink")
            .len(),
        0
    );

    // Explicit relink transfers all snapshots and deletes old orphan lineage.
    let relinked = relink_orphaned_sidecar(RelinkOrphanRequest {
        data_dir: ctx.data_dir(),
        orphan: history_orphan,
        new_target_path: &relocated,
    })
    .expect("relink local history orphan");
    assert!(matches!(relinked, RelinkOrphanOutcome::Relinked { .. }));
    assert_eq!(
        local_history_service::list_snapshots_for_path(ctx.data_dir(), &relocated)
            .expect("list snapshots after explicit relink")
            .len(),
        1
    );

    // Conflict preservation on DocumentNote when destination already has another note.
    let existing_note_target = ctx.write_file("ws/target-with-note.txt", "target\n");
    document_note_service::save_for_path(
        ctx.data_dir(),
        &existing_note_target,
        &RichNoteBody::new("Existing note on destination\n"),
    )
    .expect("existing target note");
    let note_orphan = report
        .items
        .iter()
        .find(|item| matches!(item.details, OrphanDetails::DocumentNote { .. }))
        .expect("document note orphan present");
    let conflict_outcome = relink_orphaned_sidecar(RelinkOrphanRequest {
        data_dir: ctx.data_dir(),
        orphan: note_orphan,
        new_target_path: &existing_note_target,
    })
    .expect("conflict should preserve both without error");
    assert!(matches!(
        conflict_outcome,
        RelinkOrphanOutcome::ConflictPreserved { .. }
    ));
    assert_eq!(
        document_note_service::load_for_path(ctx.data_dir(), &existing_note_target)
            .expect("existing note must stay intact")
            .map(|doc| doc.note.text)
            .as_deref(),
        Some("Existing note on destination")
    );

    // Explicit delete removes the orphaned note sidecar.
    delete_orphaned_sidecar(DeleteOrphanRequest {
        data_dir: ctx.data_dir(),
        orphan: note_orphan,
    })
    .expect("delete orphaned document note");
    let rescan = scan_orphaned_sidecars(ctx.data_dir()).expect("rescan after delete");
    assert!(
        !rescan
            .items
            .iter()
            .any(|item| matches!(item.details, OrphanDetails::DocumentNote { .. })),
        "deleted orphan should no longer appear in rescan"
    );
}
