// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for draft persistence.
//!
//! Tests exercise the full draft lifecycle: create, detect, restore, delete,
//! and orphan cleanup through `draft_service` and `DraftManifest`.

use super::common::TestContext;
use lushtext_model::persistence::draft::{
    DraftEntry, DraftManifest, DraftManifestAuthority, PreloadedDraftRestore,
};
use lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin;
use lushtext_model::persistence::session::{SessionData, SessionTab};
use lushtext_model::values::{DraftId, LineIndex, UnixMillis, UnixSecs};
use lushtext_services::filesystem::fixture;
use lushtext_services::{
    editor_io, persistence::draft_service, persistence::local_history_service,
    persistence::session_service,
};
use std::path::{Path, PathBuf};

// --- Draft ID generation ---

#[test]
fn draft_id_for_same_path_is_stable() {
    let id1 = draft_service::draft_id_for_path(&PathBuf::from("/home/user/main.rs"));
    let id2 = draft_service::draft_id_for_path(&PathBuf::from("/home/user/main.rs"));
    assert_eq!(id1, id2);
}

#[test]
fn draft_id_differs_across_paths() {
    let id1 = draft_service::draft_id_for_path(&PathBuf::from("/a.rs"));
    let id2 = draft_service::draft_id_for_path(&PathBuf::from("/b.rs"));
    assert_ne!(id1, id2);
}

#[test]
fn untitled_draft_ids_are_unique() {
    let id1 = draft_service::draft_id_for_untitled(0);
    let id2 = draft_service::draft_id_for_untitled(1);
    assert_ne!(id1, id2);
    assert!(id1.as_str().starts_with("untitled-"));
}

// --- Full draft lifecycle ---

#[test]
fn draft_lifecycle_create_detect_delete() {
    let ctx = TestContext::new();
    let file_path = ctx.write_file("project/main.rs", "fn main() {}");

    let draft_id = draft_service::draft_id_for_path(&file_path);
    let draft_content = "fn main() { println!(\"modified\"); }";

    // Create draft
    draft_service::fixture::write_body(ctx.data_dir(), &draft_id, draft_content)
        .expect("expected operation to succeed");

    // Detect draft
    let read_back = draft_service::read_draft(ctx.data_dir(), &draft_id)
        .expect("expected operation to succeed");
    assert_eq!(read_back, Some(draft_content.to_string()));

    // Delete draft
    draft_service::delete_draft_file(ctx.data_dir(), &draft_id)
        .expect("expected operation to succeed");

    // Verify deleted
    let after_delete = draft_service::read_draft(ctx.data_dir(), &draft_id)
        .expect("expected operation to succeed");
    assert_eq!(after_delete, None);
}

// --- Manifest lifecycle ---

#[test]
fn manifest_persist_and_restore() {
    let ctx = TestContext::new();

    let entry = DraftEntry::file_backed(
        "abc123",
        PathBuf::from("/project/main.rs"),
        lushtext_model::persistence::draft::BackingFreshness::Verified {
            mtime: lushtext_model::values::FileTimestamp::new(UnixSecs::new(1_700_000_000), 0),
            byte_size: lushtext_model::values::Bytes::from_bytes(0),
            file_identity: None,
            backing_sha256: None,
        },
        UnixSecs::new(1_700_000_030),
    );

    let mut manifest = DraftManifest::default();
    manifest.upsert(entry.clone());

    draft_service::save_manifest(ctx.data_dir(), &manifest).expect("expected operation to succeed");
    let loaded =
        draft_service::load_manifest(ctx.data_dir()).expect("expected operation to succeed");

    assert_eq!(loaded.drafts.len(), 1);
    assert_eq!(loaded.drafts[0], entry);
}

#[test]
fn manifest_upsert_updates_existing() {
    let ctx = TestContext::new();

    let entry1 = DraftEntry::file_backed(
        "abc",
        PathBuf::from("/a.rs"),
        lushtext_model::persistence::draft::BackingFreshness::Verified {
            mtime: lushtext_model::values::FileTimestamp::new(UnixSecs::new(1000), 0),
            byte_size: lushtext_model::values::Bytes::from_bytes(0),
            file_identity: None,
            backing_sha256: None,
        },
        UnixSecs::new(2000),
    );

    let mut manifest = DraftManifest::default();
    manifest.upsert(entry1);

    let entry2 = DraftEntry::file_backed(
        "abc",
        PathBuf::from("/a.rs"),
        lushtext_model::persistence::draft::BackingFreshness::Verified {
            mtime: lushtext_model::values::FileTimestamp::new(UnixSecs::new(3000), 0),
            byte_size: lushtext_model::values::Bytes::from_bytes(0),
            file_identity: None,
            backing_sha256: None,
        },
        UnixSecs::new(4000),
    );
    manifest.upsert(entry2);

    draft_service::save_manifest(ctx.data_dir(), &manifest).expect("expected operation to succeed");
    let loaded =
        draft_service::load_manifest(ctx.data_dir()).expect("expected operation to succeed");

    assert_eq!(loaded.drafts.len(), 1);
    assert_eq!(loaded.drafts[0].saved_at_secs, UnixSecs::new(4000));
}

// --- Orphan cleanup ---

#[test]
fn cleanup_removes_manifest_entries_without_draft_files() {
    let ctx = TestContext::new();

    let manifest = DraftManifest {
        drafts: vec![DraftEntry::file_backed(
            "ghost",
            PathBuf::from("/gone.rs"),
            lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
            UnixSecs::new(1000),
        )],
        cleanup_continuation: None,
    };

    draft_service::save_manifest(ctx.data_dir(), &manifest).expect("seed manifest");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &manifest)
        .expect("inspection should succeed");

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert_eq!(outcome.confirmed_cleaned_count(), 1);
    assert_eq!(outcome.committed_manifest_removals.len(), 1);
    assert!(
        draft_service::load_manifest(ctx.data_dir())
            .expect("load cleaned manifest")
            .drafts
            .is_empty()
    );
}

#[test]
fn cleanup_removes_draft_files_without_manifest_entries() {
    let ctx = TestContext::new();
    let orphan = DraftId::from("orphan");

    draft_service::fixture::write_body(ctx.data_dir(), &orphan, "stale content")
        .expect("expected operation to succeed");
    let manifest = DraftManifest::default();
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &manifest)
        .expect("inspection should succeed");

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert_eq!(outcome.confirmed_cleaned_count(), 1);
    assert_eq!(outcome.deleted_files.len(), 1);

    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &orphan).expect("expected operation to succeed"),
        None
    );
}

#[test]
fn cleanup_preserves_valid_drafts() {
    let ctx = TestContext::new();
    let valid = DraftId::from("valid");

    draft_service::fixture::write_body(ctx.data_dir(), &valid, "content")
        .expect("expected operation to succeed");
    let manifest = DraftManifest {
        drafts: vec![DraftEntry::file_backed(
            valid.clone(),
            PathBuf::from("/a.rs"),
            lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
            UnixSecs::new(1000),
        )],
        cleanup_continuation: None,
    };

    draft_service::save_manifest(ctx.data_dir(), &manifest).expect("seed manifest");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &manifest)
        .expect("inspection should succeed");
    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert_eq!(outcome.confirmed_cleaned_count(), 0);
    assert_eq!(
        outcome
            .latest_persisted_manifest
            .expect("trusted latest manifest")
            .drafts
            .len(),
        1
    );
    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &valid).expect("expected operation to succeed"),
        Some("content".into())
    );
}

// --- Edge cases ---

#[test]
fn write_draft_with_large_content() {
    let ctx = TestContext::new();
    let large = DraftId::from("large");
    let large_content = "a".repeat(1_000_000); // 1MB
    draft_service::fixture::write_body(ctx.data_dir(), &large, &large_content)
        .expect("expected operation to succeed");
    let read_back =
        draft_service::read_draft(ctx.data_dir(), &large).expect("expected operation to succeed");
    assert_eq!(read_back.as_deref(), Some(large_content.as_str()));
}

#[test]
fn write_draft_with_unicode_content() {
    let ctx = TestContext::new();
    let unicode = DraftId::from("unicode");
    let content = "fn main() { println!(\"日本語\"); } // 🦀\n";
    draft_service::fixture::write_body(ctx.data_dir(), &unicode, content)
        .expect("expected operation to succeed");
    let read_back =
        draft_service::read_draft(ctx.data_dir(), &unicode).expect("expected operation to succeed");
    assert_eq!(read_back, Some(content.to_string()));
}

#[test]
fn manifest_find_by_path_with_multiple_entries() {
    let manifest = DraftManifest {
        drafts: vec![
            DraftEntry::file_backed(
                "id1",
                PathBuf::from("/a.rs"),
                lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                UnixSecs::new(1000),
            ),
            DraftEntry::file_backed(
                "id2",
                PathBuf::from("/b.rs"),
                lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                UnixSecs::new(2000),
            ),
            DraftEntry::untitled("id3", UnixSecs::new(3000)),
        ],
        cleanup_continuation: None,
    };

    assert_eq!(
        manifest
            .find_by_path(std::path::Path::new("/b.rs"))
            .expect("expected operation to succeed")
            .draft_id,
        DraftId::from("id2")
    );
    assert!(
        manifest
            .find_by_path(std::path::Path::new("/c.rs"))
            .is_none()
    );
}

#[test]
fn manifest_remove_by_path_leaves_others_intact() {
    let mut manifest = DraftManifest {
        drafts: vec![
            DraftEntry::file_backed(
                "id1",
                PathBuf::from("/a.rs"),
                lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                UnixSecs::new(1000),
            ),
            DraftEntry::file_backed(
                "id2",
                PathBuf::from("/b.rs"),
                lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                UnixSecs::new(2000),
            ),
        ],
        cleanup_continuation: None,
    };

    assert!(manifest.remove_by_path(std::path::Path::new("/a.rs")));
    assert_eq!(manifest.drafts.len(), 1);
    assert_eq!(manifest.drafts[0].draft_id, DraftId::from("id2"));
}

#[test]
fn delete_nonexistent_draft_is_ok() {
    let ctx = TestContext::new();
    draft_service::delete_draft_file(ctx.data_dir(), &DraftId::from("does_not_exist"))
        .expect("expected operation to succeed");
}

// --- Revalidation and partial outcomes ---

#[test]
fn cleanup_preserves_body_when_manifest_entry_appears_after_inspection() {
    let ctx = TestContext::new();
    let orphan = DraftId::from("orphan");
    draft_service::fixture::write_body(ctx.data_dir(), &orphan, "new recovery body")
        .expect("write orphan candidate");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &DraftManifest::default())
        .expect("inspection should succeed");
    let new_entry = DraftEntry::file_backed(
        orphan.clone(),
        PathBuf::from("/new.rs"),
        lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
        UnixSecs::new(2000),
    );
    draft_service::save_manifest(
        ctx.data_dir(),
        &DraftManifest {
            drafts: vec![new_entry.clone()],
            cleanup_continuation: None,
        },
    )
    .expect("commit concurrent manifest entry");

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert!(outcome.deleted_files.is_empty());
    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &orphan).expect("read retained body"),
        Some("new recovery body".to_string())
    );
    assert_eq!(
        draft_service::load_manifest(ctx.data_dir())
            .expect("load latest manifest")
            .drafts,
        vec![new_entry]
    );
}

#[test]
fn cleanup_preserves_new_orphan_body_generation_written_after_inspection() {
    let ctx = TestContext::new();
    let orphan = DraftId::from("orphan");
    draft_service::fixture::write_body(ctx.data_dir(), &orphan, "old body")
        .expect("write inspected body");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &DraftManifest::default())
        .expect("inspect old body generation");
    draft_service::fixture::write_body(ctx.data_dir(), &orphan, "new body")
        .expect("replace body atomically");

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert!(outcome.deleted_files.is_empty());
    assert!(outcome.retained.iter().any(|retained| {
        retained.draft_id.as_ref().map(DraftId::as_str) == Some("orphan")
            && retained.reason
                == draft_service::DraftOrphanCleanupRetentionReason::BodyGenerationChanged
    }));
    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &orphan).expect("read newer body"),
        Some("new body".to_string())
    );
}

#[test]
fn cleanup_preserves_manifest_when_body_reappears_after_inspection() {
    let ctx = TestContext::new();
    let reappeared = DraftId::from("reappeared");
    let entry = DraftEntry::untitled(reappeared.clone(), UnixSecs::new(1000));
    let manifest = DraftManifest {
        drafts: vec![entry.clone()],
        cleanup_continuation: None,
    };
    draft_service::save_manifest(ctx.data_dir(), &manifest).expect("seed manifest");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &manifest)
        .expect("inspection should find missing body");
    draft_service::fixture::write_body(ctx.data_dir(), &reappeared, "new body")
        .expect("write concurrent body");

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert!(outcome.committed_manifest_removals.is_empty());
    assert_eq!(
        draft_service::load_manifest(ctx.data_dir())
            .expect("load retained manifest")
            .drafts,
        vec![entry]
    );
}

#[test]
fn cleanup_preserves_newer_same_id_generation() {
    let ctx = TestContext::new();
    let old = DraftEntry::file_backed(
        "same",
        PathBuf::from("/old.rs"),
        lushtext_model::persistence::draft::BackingFreshness::Verified {
            mtime: lushtext_model::values::FileTimestamp::new(UnixSecs::new(1), 0),
            byte_size: lushtext_model::values::Bytes::from_bytes(0),
            file_identity: None,
            backing_sha256: None,
        },
        UnixSecs::new(1),
    );
    let newer = DraftEntry::file_backed(
        "same",
        PathBuf::from("/new.rs"),
        lushtext_model::persistence::draft::BackingFreshness::Verified {
            mtime: lushtext_model::values::FileTimestamp::new(UnixSecs::new(2), 0),
            byte_size: lushtext_model::values::Bytes::from_bytes(0),
            file_identity: None,
            backing_sha256: None,
        },
        UnixSecs::new(2),
    );
    let old_manifest = DraftManifest {
        drafts: vec![old],
        cleanup_continuation: None,
    };
    draft_service::save_manifest(ctx.data_dir(), &old_manifest).expect("seed old manifest");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &old_manifest)
        .expect("inspect old generation");
    draft_service::save_manifest(
        ctx.data_dir(),
        &DraftManifest {
            drafts: vec![newer.clone()],
            cleanup_continuation: None,
        },
    )
    .expect("commit newer generation");

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert!(outcome.committed_manifest_removals.is_empty());
    assert_eq!(
        draft_service::load_manifest(ctx.data_dir())
            .expect("load newer manifest")
            .drafts,
        vec![newer]
    );
}

#[test]
fn cleanup_reports_already_absent_body_without_counting_deletion() {
    let ctx = TestContext::new();
    let vanished = DraftId::from("vanished");
    draft_service::fixture::write_body(ctx.data_dir(), &vanished, "body").expect("write body");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &DraftManifest::default())
        .expect("inspect body");
    fixture::remove_file(&draft_service::drafts_dir(ctx.data_dir()).join("vanished.draft"));

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert_eq!(outcome.already_absent_files.len(), 1);
    assert_eq!(outcome.confirmed_cleaned_count(), 0);
}

#[test]
fn cleanup_reports_partial_success_without_counting_retained_body() {
    let ctx = TestContext::new();
    let deleted = DraftId::from("deleted");
    let changed = DraftId::from("changed");
    draft_service::fixture::write_body(ctx.data_dir(), &deleted, "body").expect("write first body");
    draft_service::fixture::write_body(ctx.data_dir(), &changed, "body")
        .expect("write second body");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &DraftManifest::default())
        .expect("inspect both bodies");
    let changed_path = draft_service::drafts_dir(ctx.data_dir()).join("changed.draft");
    fixture::remove_file(&changed_path);
    fixture::create_dir_all(&changed_path);

    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);

    assert_eq!(outcome.deleted_files.len(), 1);
    assert_eq!(outcome.confirmed_cleaned_count(), 1);
    assert!(outcome.retained.iter().any(|retained| {
        retained.draft_id.as_ref().map(DraftId::as_str) == Some("changed")
            && retained.reason
                == draft_service::DraftOrphanCleanupRetentionReason::BodyNotRegularFile
    }));
}

#[cfg(unix)]
#[test]
fn cleanup_reports_delete_failure_and_preserves_body() {
    let ctx = TestContext::new();
    let blocked = DraftId::from("blocked");
    draft_service::fixture::write_body(ctx.data_dir(), &blocked, "body").expect("write body");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &DraftManifest::default())
        .expect("inspect body");
    let outcome = draft_service::execute_orphan_cleanup_with_fault_for_test(
        ctx.data_dir(),
        plan,
        draft_service::DraftOrphanCleanupFault::Delete,
    );
    assert!(outcome.deleted_files.is_empty());
    assert!(
        outcome
            .failures
            .iter()
            .any(|failure| matches!(failure, draft_service::DraftOrphanCleanupFailure::Delete(_)))
    );
    assert!(
        draft_service::read_draft(ctx.data_dir(), &blocked)
            .expect("read retained body")
            .is_some()
    );
}

#[cfg(unix)]
#[test]
fn cleanup_reports_manifest_write_failure_without_committing_removal() {
    let ctx = TestContext::new();
    let entry = DraftEntry::untitled("ghost", UnixSecs::new(1));
    let manifest = DraftManifest {
        drafts: vec![entry.clone()],
        cleanup_continuation: None,
    };
    draft_service::save_manifest(ctx.data_dir(), &manifest).expect("seed manifest");
    let plan = draft_service::inspect_orphan_cleanup(ctx.data_dir(), &manifest)
        .expect("inspect missing body");
    let outcome = draft_service::execute_orphan_cleanup_with_fault_for_test(
        ctx.data_dir(),
        plan,
        draft_service::DraftOrphanCleanupFault::Manifest,
    );
    assert!(outcome.committed_manifest_removals.is_empty());
    assert!(outcome.failures.iter().any(|failure| matches!(
        failure,
        draft_service::DraftOrphanCleanupFailure::Manifest(
            draft_service::DraftOrphanCleanupManifestError::Write { .. }
        )
    )));
    assert_eq!(
        draft_service::load_manifest(ctx.data_dir())
            .expect("load unmodified manifest")
            .drafts,
        vec![entry]
    );
}

// --- Batch draft preload (used by load_session_and_drafts) ---

#[test]
fn batch_preload_reads_matching_drafts() {
    let ctx = TestContext::new();

    // Create drafts for two paths.
    let path_a = PathBuf::from("/home/user/a.rs");
    let path_b = PathBuf::from("/home/user/b.rs");
    let id_a = draft_service::draft_id_for_path(&path_a);
    let id_b = draft_service::draft_id_for_path(&path_b);

    draft_service::fixture::write_body(ctx.data_dir(), &id_a, "content_a")
        .expect("expected operation to succeed");
    draft_service::fixture::write_body(ctx.data_dir(), &id_b, "content_b")
        .expect("expected operation to succeed");

    let manifest = DraftManifest {
        drafts: vec![
            DraftEntry::file_backed(
                id_a.clone(),
                path_a,
                lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                UnixSecs::new(1000),
            ),
            DraftEntry::file_backed(
                id_b.clone(),
                path_b,
                lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                UnixSecs::new(1000),
            ),
        ],
        cleanup_continuation: None,
    };

    // Simulate the batch preload loop from load_session_and_drafts.
    let mut preloaded = std::collections::HashMap::new();
    for entry in &manifest.drafts {
        if let Ok(Some(content)) = draft_service::read_draft(ctx.data_dir(), &entry.draft_id) {
            preloaded.insert(entry.draft_id.clone(), content);
        }
    }

    assert_eq!(preloaded.len(), 2);
    assert_eq!(preloaded[&id_a], "content_a");
    assert_eq!(preloaded[&id_b], "content_b");
}

#[test]
fn batch_preload_skips_missing_draft_files() {
    let ctx = TestContext::new();

    // Manifest entry exists but draft file does not.
    let path = PathBuf::from("/home/user/gone.rs");
    let id = draft_service::draft_id_for_path(&path);

    let manifest = DraftManifest {
        drafts: vec![DraftEntry::file_backed(
            id,
            path,
            lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
            UnixSecs::new(1000),
        )],
        cleanup_continuation: None,
    };

    let mut preloaded = std::collections::HashMap::new();
    for entry in &manifest.drafts {
        if let Ok(Some(content)) = draft_service::read_draft(ctx.data_dir(), &entry.draft_id) {
            preloaded.insert(entry.draft_id.clone(), content);
        }
    }

    // Missing file should be silently skipped.
    assert!(preloaded.is_empty());
}

#[test]
fn multi_start_manifest_repair_preserves_every_body_through_all_cleanup_pages() {
    let ctx = TestContext::new();
    let drafts_dir = draft_service::drafts_dir(ctx.data_dir());
    fixture::create_dir_all(&drafts_dir);
    let mut legacy_first_page = Vec::new();
    for index in 0..draft_service::MAX_MANIFEST_REPAIR_DRAFT_SCAN {
        let draft_id = format!("untitled-integration-{index:04}");
        fixture::write_text(
            &drafts_dir.join(format!("{draft_id}.draft")),
            "recovery body",
        );
        if index < draft_service::MAX_MANIFEST_REPAIR_PAGE_ENTRIES {
            legacy_first_page.push(DraftEntry::untitled(draft_id, UnixSecs::new(1)));
        }
    }
    draft_service::save_manifest(
        ctx.data_dir(),
        &DraftManifest {
            drafts: legacy_first_page,
            cleanup_continuation: None,
        },
    )
    .expect("seed an authoritative-looking legacy first-page subset");

    let first = draft_service::load_restore_state(ctx.data_dir());
    assert!(first.manifest_authority.is_trusted());
    assert!(first.manifest_repair_metrics.pages_scanned > 1);
    assert!(first.manifest_repair_metrics.reached_terminal_inventory);
    assert_eq!(
        first.manifest.drafts.len(),
        draft_service::MAX_MANIFEST_REPAIR_DRAFT_SCAN
    );

    let second = draft_service::load_restore_state(ctx.data_dir());
    assert!(second.manifest_authority.is_trusted());
    assert_eq!(
        second.manifest.drafts.len(),
        draft_service::MAX_MANIFEST_REPAIR_DRAFT_SCAN
    );

    let mut manifest = second.manifest;
    let mut manifest_offset = 0usize;
    let mut pages = 0usize;
    loop {
        pages = pages.saturating_add(1);
        assert!(pages <= 16, "bounded cleanup continuation must terminate");
        let plan =
            draft_service::inspect_orphan_cleanup_from(ctx.data_dir(), &manifest, manifest_offset)
                .expect("inspect cleanup page");
        let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);
        assert!(outcome.deleted_files.is_empty());
        assert!(outcome.committed_manifest_removals.is_empty());
        manifest = draft_service::load_manifest(ctx.data_dir()).expect("reload manifest");
        if !outcome.has_more_work {
            break;
        }
        manifest_offset = outcome.next_manifest_offset.unwrap_or(0);
    }

    assert!(pages > 1);
    assert_eq!(
        manifest.drafts.len(),
        draft_service::MAX_MANIFEST_REPAIR_DRAFT_SCAN
    );
    for entry in &manifest.drafts {
        assert!(fixture::exists(
            &drafts_dir.join(format!("{}.draft", entry.draft_id))
        ));
    }
    eprintln!(
        "draft-repair-closeout-evidence startup_passes=2 repair_pages={} repair_page_entries_limit={} raw_entries_visited={} entries_scanned={} bodies_seen={} manifest_entries={} retained_metadata_bytes={} diagnostics={} terminal_inventory={} cleanup_pages={} surviving_bodies={}",
        first.manifest_repair_metrics.pages_scanned,
        draft_service::MAX_MANIFEST_REPAIR_PAGE_ENTRIES,
        first.manifest_repair_metrics.raw_entries_visited,
        first.manifest_repair_metrics.entries_scanned,
        first.manifest_repair_metrics.draft_bodies_seen,
        first.manifest_repair_metrics.manifest_entries_retained,
        first.manifest_repair_metrics.retained_metadata_bytes,
        first.manifest_repair_metrics.diagnostics_emitted,
        first.manifest_repair_metrics.reached_terminal_inventory,
        pages,
        manifest.drafts.len(),
    );
}

// --- Crash-window recovery and stale-draft preservation (formal-verification phase 0) ---

fn file_session(paths: &[&Path]) -> SessionData {
    SessionData {
        tabs: paths
            .iter()
            .map(|path| SessionTab {
                path: Some(path.to_path_buf()),
                draft_id: None,
                cursor_line: LineIndex::ZERO,
                cursor_col: 0,
                scroll_line: 0,
                pinned: false,
            })
            .collect(),
        active_tab_index: Some(0),
    }
}

fn set_aside_names(data_dir: &Path) -> Vec<String> {
    let dir = draft_service::set_aside_dir(data_dir);
    if fixture::exists(&dir) {
        fixture::entry_names(&dir)
    } else {
        Vec::new()
    }
}

/// A crash between a first file-backed body write and the batch commit leaves
/// an unregistered stable-path-hash body. It must not wedge the journal, and
/// its content must stay recoverable.
#[test]
fn unregistered_path_hash_body_is_attributed_from_session_and_journal_stays_trusted() {
    let ctx = TestContext::new();
    let file_path = ctx.write_file("project/notes.md", "on disk");
    let draft_id = draft_service::draft_id_for_path(&file_path);
    draft_service::save_manifest(ctx.data_dir(), &DraftManifest::default())
        .expect("seed a trusted empty manifest");
    draft_service::fixture::write_body(ctx.data_dir(), &draft_id, "orphaned unsaved edits")
        .expect("write the crash-window body");
    let session = file_session(&[&file_path]);
    session_service::save(ctx.data_dir(), &session).expect("save session");

    let commit = draft_service::update_manifest(
        ctx.data_dir(),
        &session,
        DraftManifestAuthority::TRUSTED,
        |_| {},
    )
    .expect("an unregistered path-hash body must not wedge the manifest");
    assert!(commit.authority.is_trusted());
    let entry = commit
        .manifest
        .find_by_id(&draft_id)
        .expect("reconciliation attributes the body to the session tab");
    assert_eq!(entry.original_path(), Some(file_path.as_path()));
    assert_eq!(
        entry.backing_freshness(),
        Some(lushtext_model::persistence::draft::BackingFreshness::UnprovenLeftover)
    );

    // Unprovable freshness never restores over the file; the edits are kept in
    // the file's local history instead.
    let restore = draft_service::load_restore_state(ctx.data_dir());
    assert!(restore.manifest_authority.is_trusted());
    assert!(!matches!(
        restore.preloaded_drafts.get(&draft_id),
        Some(PreloadedDraftRestore::Content(..))
    ));
    let snapshots = local_history_service::list_snapshots_for_path(ctx.data_dir(), &file_path)
        .expect("list local history");
    let preserved = snapshots
        .iter()
        .find(|meta| meta.origin == LocalHistorySnapshotOrigin::Periodic)
        .expect("the orphaned edits are preserved as a while-editing snapshot");
    let snapshot = local_history_service::load_snapshot_for_path(
        ctx.data_dir(),
        &file_path,
        &preserved.snapshot_id,
    )
    .expect("load snapshot")
    .expect("snapshot exists");
    assert_eq!(snapshot.text, "orphaned unsaved edits");
    // A rebuilt entry is also copied aside at reconstruction, and local
    // history retention can never prune that copy.
    let names = set_aside_names(ctx.data_dir());
    assert!(!names.is_empty());
    for name in &names {
        fixture::assert_text(
            &draft_service::set_aside_dir(ctx.data_dir()).join(name),
            "orphaned unsaved edits",
        );
    }
}

/// A body nothing can attribute is moved aside, never deleted, and stops
/// blocking later manifest commits and orphan cleanup.
#[test]
fn unattributable_path_hash_body_is_set_aside_and_journal_stays_trusted() {
    let ctx = TestContext::new();
    let unknown = draft_service::draft_id_for_path(Path::new("/nowhere/lost.md"));
    draft_service::save_manifest(ctx.data_dir(), &DraftManifest::default())
        .expect("seed a trusted empty manifest");
    draft_service::fixture::write_body(ctx.data_dir(), &unknown, "edits with no owner")
        .expect("write the crash-window body");

    let commit = draft_service::update_manifest(
        ctx.data_dir(),
        &SessionData::default(),
        DraftManifestAuthority::TRUSTED,
        |_| {},
    )
    .expect("an unattributable body must not wedge the manifest");
    assert!(commit.authority.is_trusted());
    assert!(commit.manifest.find_by_id(&unknown).is_none());
    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &unknown).expect("read"),
        None
    );
    let names = set_aside_names(ctx.data_dir());
    assert_eq!(
        names.len(),
        1,
        "the body is preserved in the set-aside area"
    );
    let set_aside = draft_service::set_aside_dir(ctx.data_dir()).join(&names[0]);
    fixture::assert_text(&set_aside, "edits with no owner");

    // Orphan cleanup never touches the set-aside area.
    let manifest = draft_service::load_manifest(ctx.data_dir()).expect("load manifest");
    let plan =
        draft_service::inspect_orphan_cleanup(ctx.data_dir(), &manifest).expect("inspect cleanup");
    let outcome = draft_service::execute_orphan_cleanup(ctx.data_dir(), plan);
    assert!(outcome.deleted_files.is_empty());
    fixture::assert_text(&set_aside, "edits with no owner");
}

/// A stale file-backed draft is preserved as a `Periodic` local-history
/// snapshot, byte-identical and timestamped with the draft's save time,
/// before its journal record is retired.
#[test]
fn stale_file_draft_is_preserved_as_periodic_local_history_snapshot() {
    let ctx = TestContext::new();
    let file_path = ctx.write_file("stale.txt", "current disk content");
    let draft_id = draft_service::draft_id_for_path(&file_path);
    let body = "stale draft content\nwith two lines";
    draft_service::fixture::write_body(ctx.data_dir(), &draft_id, body).expect("write draft");
    let current_mtime = editor_io::mtime_secs(&file_path).expect("file mtime");
    let saved_at_secs = UnixSecs::new(1_700_000_030);
    draft_service::save_manifest(
        ctx.data_dir(),
        &DraftManifest {
            drafts: vec![DraftEntry::file_backed(
                draft_id.clone(),
                file_path.clone(),
                lushtext_model::persistence::draft::BackingFreshness::Verified {
                    mtime: lushtext_model::values::FileTimestamp::new(
                        UnixSecs::new(current_mtime.get().saturating_sub(1)),
                        0,
                    ),
                    byte_size: lushtext_model::values::Bytes::from_bytes(0),
                    file_identity: None,
                    backing_sha256: None,
                },
                saved_at_secs,
            )],
            cleanup_continuation: None,
        },
    )
    .expect("save manifest");
    session_service::save(ctx.data_dir(), &file_session(&[&file_path])).expect("save session");

    let restore = draft_service::load_restore_state(ctx.data_dir());

    assert!(restore.manifest.find_by_id(&draft_id).is_none());
    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &draft_id).expect("read draft"),
        None
    );
    let snapshots = local_history_service::list_snapshots_for_path(ctx.data_dir(), &file_path)
        .expect("list local history");
    let preserved = snapshots
        .iter()
        .find(|meta| meta.origin == LocalHistorySnapshotOrigin::Periodic)
        .expect("stale edits are kept in local history");
    assert_eq!(
        preserved.captured_at_millis,
        UnixMillis::new(saved_at_secs.get() * 1000)
    );
    let snapshot = local_history_service::load_snapshot_for_path(
        ctx.data_dir(),
        &file_path,
        &preserved.snapshot_id,
    )
    .expect("load snapshot")
    .expect("snapshot exists");
    assert_eq!(snapshot.text.as_bytes(), body.as_bytes());
    // Local history prunes oldest-first, so a byte-identical copy is also kept
    // in the set-aside area, which nothing prunes.
    let names = set_aside_names(ctx.data_dir());
    assert_eq!(names.len(), 1);
    fixture::assert_text(
        &draft_service::set_aside_dir(ctx.data_dir()).join(&names[0]),
        body,
    );
}

/// A stale draft for a file local history does not accept (> 50 MB) is kept
/// byte-identically in the drafts set-aside area instead.
#[test]
fn stale_draft_for_file_outside_local_history_policy_is_set_aside() {
    let ctx = TestContext::new();
    let file_path = ctx.path().join("huge.log");
    fixture::create_sparse_file(
        &file_path,
        lushtext_model::document::document_scale::HISTORY_UNAVAILABLE_BYTES + 1,
    );
    let draft_id = draft_service::draft_id_for_path(&file_path);
    let body = "edits to a very large file";
    draft_service::fixture::write_body(ctx.data_dir(), &draft_id, body).expect("write draft");
    let current_mtime = editor_io::mtime_secs(&file_path).expect("file mtime");
    draft_service::save_manifest(
        ctx.data_dir(),
        &DraftManifest {
            drafts: vec![DraftEntry::file_backed(
                draft_id.clone(),
                file_path.clone(),
                lushtext_model::persistence::draft::BackingFreshness::Verified {
                    mtime: lushtext_model::values::FileTimestamp::new(
                        UnixSecs::new(current_mtime.get().saturating_sub(1)),
                        0,
                    ),
                    byte_size: lushtext_model::values::Bytes::from_bytes(0),
                    file_identity: None,
                    backing_sha256: None,
                },
                UnixSecs::new(1_700_000_030),
            )],
            cleanup_continuation: None,
        },
    )
    .expect("save manifest");
    session_service::save(ctx.data_dir(), &file_session(&[&file_path])).expect("save session");

    let restore = draft_service::load_restore_state(ctx.data_dir());

    assert!(restore.manifest.find_by_id(&draft_id).is_none());
    assert_eq!(
        draft_service::read_draft(ctx.data_dir(), &draft_id).expect("read draft"),
        None
    );
    let names = set_aside_names(ctx.data_dir());
    assert_eq!(names.len(), 1, "the stale body is set aside");
    fixture::assert_text(
        &draft_service::set_aside_dir(ctx.data_dir()).join(&names[0]),
        body,
    );
    assert!(
        local_history_service::list_snapshots_for_path(ctx.data_dir(), &file_path)
            .expect("list local history")
            .is_empty()
    );
}
